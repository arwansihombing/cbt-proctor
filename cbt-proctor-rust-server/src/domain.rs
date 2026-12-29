use crate::auth::{authenticate_key, extract_client_ip, extract_user_agent, write_audit_log};
use crate::routes::AppState;
use axum::{
    extract::{Query, Request, State},
    http::{header, HeaderMap, StatusCode},
    middleware::Next,
    response::{IntoResponse, Response},
    Json,
};
use serde::Deserialize;
use serde_json::json;
use sqlx::Row;
use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::Arc;

#[derive(Debug, Deserialize)]
pub struct SetCustomDomainRequest {
    pub domain: String,
}

/// Validates a custom domain FQDN (no TXT verification required per Decision Q-F).
pub fn validate_custom_domain(raw: &str) -> Result<String, &'static str> {
    let d = raw.trim().trim_end_matches('.').to_ascii_lowercase();
    if d.is_empty() || d.len() > 253 {
        return Err("INVALID_DOMAIN_LENGTH");
    }
    if d.contains('/') || d.contains(':') || d.contains(' ') || d.contains('*') {
        return Err("INVALID_DOMAIN_CHARS");
    }
    if d.parse::<IpAddr>().is_ok() {
        return Err("IP_LITERAL_NOT_ALLOWED");
    }
    let labels: Vec<&str> = d.split('.').collect();
    if labels.len() < 2 {
        return Err("MISSING_TLD");
    }
    for label in &labels {
        if label.is_empty() || label.len() > 63 {
            return Err("INVALID_LABEL_LENGTH");
        }
        if label.starts_with('-') || label.ends_with('-') {
            return Err("INVALID_LABEL_HYPHEN");
        }
        if !label.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
            return Err("INVALID_LABEL_CHARS");
        }
    }
    Ok(d)
}

pub fn is_local_host(host: &str) -> bool {
    let clean = host
        .split(':')
        .next()
        .unwrap_or("")
        .trim_matches(['[', ']'])
        .to_ascii_lowercase();
    matches!(
        clean.as_str(),
        "localhost" | "127.0.0.1" | "0.0.0.0" | "::1" | ""
    )
}

pub async fn is_registered_domain(pool: &sqlx::PgPool, domain: &str) -> bool {
    let clean = domain
        .split(':')
        .next()
        .unwrap_or("")
        .trim()
        .trim_end_matches('.')
        .to_ascii_lowercase();
    let count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM tenants
         WHERE LOWER(domain_custom) = $1 OR LOWER(domain_system) = $1",
    )
    .bind(&clean)
    .fetch_one(pool)
    .await
    .unwrap_or(0);
    count > 0
}

/// Optional Host header guard middleware (allows localhost + registered tenant domains, else 404).
pub async fn host_tenant_guard(
    State(state): State<Arc<AppState>>,
    req: Request,
    next: Next,
) -> Response {
    let path = req.uri().path();
    // Always allow health & Caddy ask endpoints
    if path == "/api/v1/health" || path == "/api/v1/domain/allow" {
        return next.run(req).await;
    }
    if let Some(host_hdr) = req
        .headers()
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
    {
        if !is_local_host(host_hdr) && !is_registered_domain(state.db.pool(), host_hdr).await {
            return (
                StatusCode::NOT_FOUND,
                Json(json!({ "status": "ERROR", "code": "DOMAIN_NOT_REGISTERED", "message": "Domain belum terdaftar pada tenant mana pun." })),
            )
                .into_response();
        }
    }
    next.run(req).await
}

fn err_resp(err: (StatusCode, &'static str, &'static str)) -> Response {
    (
        err.0,
        Json(json!({ "status": "ERROR", "code": err.1, "message": err.2 })),
    )
        .into_response()
}

/// GET /api/v1/admin/domain
pub async fn get_admin_domain(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    let auth = match authenticate_key(state.db.pool(), &headers, "/api/v1/admin/domain", "admin:*")
        .await
    {
        Ok(a) => a,
        Err(e) => return err_resp(e),
    };
    let row = sqlx::query("SELECT code, domain_custom, domain_system FROM tenants WHERE id = $1")
        .bind(auth.tenant_id)
        .fetch_optional(state.db.pool())
        .await;
    match row.ok().flatten() {
        Some(r) => {
            let custom: Option<String> = r.get(1);
            let sys: Option<String> = r.get(2);
            let tls_status = if custom.is_some() {
                "ON_DEMAND_ACTIVE"
            } else {
                "WILDCARD_ACTIVE"
            };
            (
                StatusCode::OK,
                Json(json!({
                    "tenant_code": r.get::<String, _>(0),
                    "domain_custom": custom,
                    "domain_system": sys,
                    "tls_status": tls_status,
                    "txt_verification_required": false
                })),
            )
                .into_response()
        }
        None => (
            StatusCode::NOT_FOUND,
            Json(json!({ "status": "ERROR", "message": "Tenant tidak ditemukan." })),
        )
            .into_response(),
    }
}

/// POST /api/v1/admin/domain/custom — activates immediately (no TXT verification, Q-F / SEC-57).
pub async fn set_custom_domain(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(req): Json<SetCustomDomainRequest>,
) -> Response {
    let auth = match authenticate_key(
        state.db.pool(),
        &headers,
        "/api/v1/admin/domain/custom",
        "admin:*",
    )
    .await
    {
        Ok(a) => a,
        Err(e) => return err_resp(e),
    };
    let domain = match validate_custom_domain(&req.domain) {
        Ok(d) => d,
        Err(code) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "status": "ERROR", "code": code, "message": "Format custom domain tidak valid." })),
            )
                .into_response()
        }
    };
    let res = sqlx::query("UPDATE tenants SET domain_custom = $1 WHERE id = $2")
        .bind(&domain)
        .bind(auth.tenant_id)
        .execute(state.db.pool())
        .await;
    match res {
        Ok(_) => {
            let _ = write_audit_log(
                state.db.pool(),
                &auth.owner_id,
                &auth.owner_type,
                auth.tenant_id,
                "domain.custom.set",
                &domain,
                json!({ "immediate_active": true, "txt_required": false }),
                &extract_client_ip(&headers),
                &extract_user_agent(&headers),
            )
            .await;
            (
                StatusCode::OK,
                Json(json!({
                    "status": "ACTIVE",
                    "domain_custom": domain,
                    "tls_status": "ON_DEMAND_READY"
                })),
            )
                .into_response()
        }
        Err(e) => (
            StatusCode::CONFLICT,
            Json(json!({ "status": "ERROR", "message": format!("Domain sudah dipakai tenant lain: {e}") })),
        )
            .into_response(),
    }
}

/// DELETE /api/v1/admin/domain/custom
pub async fn delete_custom_domain(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Response {
    let auth = match authenticate_key(
        state.db.pool(),
        &headers,
        "/api/v1/admin/domain/custom",
        "admin:*",
    )
    .await
    {
        Ok(a) => a,
        Err(e) => return err_resp(e),
    };
    let _ = sqlx::query("UPDATE tenants SET domain_custom = NULL WHERE id = $1")
        .bind(auth.tenant_id)
        .execute(state.db.pool())
        .await;
    (StatusCode::OK, Json(json!({ "status": "REMOVED" }))).into_response()
}

/// Caddy `on_demand_tls { ask }` endpoint: GET /api/v1/domain/allow?domain=...
pub async fn caddy_allow_domain(
    State(state): State<Arc<AppState>>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let domain = query.get("domain").map(|s| s.as_str()).unwrap_or("");
    if !domain.trim().is_empty() && is_registered_domain(state.db.pool(), domain).await {
        (
            StatusCode::OK,
            Json(json!({ "allowed": true, "domain": domain })),
        )
            .into_response()
    } else {
        (
            StatusCode::NOT_FOUND,
            Json(json!({ "allowed": false, "domain": domain })),
        )
            .into_response()
    }
}

/// Decision D5: GET /.well-known/assetlinks.json for Android App Links (`*.cbt.dinas.id`).
pub async fn serve_assetlinks() -> Response {
    let fp = std::env::var("ANDROID_CERT_SHA256")
        .unwrap_or_else(|_| "00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00".to_string());
    (
        StatusCode::OK,
        [(header::CONTENT_TYPE, "application/json")],
        Json(json!([{
            "relation": ["delegate_permission/common.handle_all_urls"],
            "target": {
                "namespace": "android_app",
                "package_name": "com.proctor.exam",
                "sha256_cert_fingerprints": [fp]
            }
        }])),
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sec57_custom_domain_validation() {
        assert_eq!(
            validate_custom_domain("cbt.sman1.sch.id").unwrap(),
            "cbt.sman1.sch.id"
        );
        assert!(validate_custom_domain("127.0.0.1").is_err());
        assert!(validate_custom_domain("*.cbt.dinas.id").is_err());
        assert!(validate_custom_domain("http://cbt.sman1.sch.id").is_err());
        assert!(validate_custom_domain("localhost").is_err());
    }

    #[tokio::test]
    async fn sec58_sec59_registered_domain_lookup() {
        let url = std::env::var("DATABASE_URL")
            .unwrap_or_else(|_| "postgres://postgres:test@localhost:5432/cbt".to_string());
        let db = crate::db::ServerDb::connect(&url).await.unwrap();
        assert!(is_registered_domain(db.pool(), "sman1.cbt.dinas.id").await);
        assert!(!is_registered_domain(db.pool(), "unregistered-evil.example").await);
    }
}
