use crate::auth::{
    authenticate_key, create_api_key, extract_client_ip, extract_user_agent, revoke_api_key,
    rotate_api_key, school_code_for_tenant_id, tenant_id_for_school_code, write_audit_log,
};
use crate::deeplink::{sign_deep_link, DEFAULT_DEEP_LINK_TTL_SECS};
use crate::routes::AppState;
use axum::{
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use chrono::Utc;
use serde_json::json;
use sqlx::Row;
use std::collections::HashMap;
use std::sync::Arc;
use uuid::Uuid;

fn err_resp(err: (StatusCode, &'static str, &'static str)) -> Response {
    (
        err.0,
        Json(json!({ "status": "ERROR", "code": err.1, "message": err.2 })),
    )
        .into_response()
}

/// T10: GET /api/v1/lms/schedules (auth `X-LMS-Api-Key`, scope `lms:schedule:read` only).
/// Returns ONLY published exams for this tenant or DINAS cross-exams targeting this tenant.
/// Never leaks keys, hashes, DEKs, or session tokens.
pub async fn get_lms_schedules_v2(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let auth = match authenticate_key(
        state.db.pool(),
        &headers,
        "/api/v1/lms/schedules",
        "lms:schedule:read",
    )
    .await
    {
        Ok(a) => a,
        Err(e) => return err_resp(e),
    };

    let school_code = school_code_for_tenant_id(state.db.pool(), auth.tenant_id)
        .await
        .unwrap_or_default();
    let domain: String = sqlx::query_scalar(
        "SELECT COALESCE(NULLIF(domain_custom,''), NULLIF(domain_system,''), 'cbt.dinas.id')
         FROM tenants WHERE id = $1",
    )
    .bind(auth.tenant_id)
    .fetch_optional(state.db.pool())
    .await
    .ok()
    .flatten()
    .unwrap_or_else(|| "cbt.dinas.id".to_string());

    let date_from = query.get("date_from").map(|s| s.trim()).unwrap_or("");
    let date_to = query.get("date_to").map(|s| s.trim()).unwrap_or("");

    let rows = sqlx::query(
        "SELECT id, title, subject, teacher_name, target_classes, room_name,
                scheduled_start_iso, scheduled_end_iso, language, scope
         FROM exams
         WHERE status = 'published'
           AND (tenant_id = $1 OR (scope = 'DINAS' AND $1 = ANY(target_schools)))
         ORDER BY scheduled_start_iso ASC, created_at_ms DESC",
    )
    .bind(auth.tenant_id)
    .fetch_all(state.db.pool())
    .await
    .unwrap_or_default();

    let mut schedules = Vec::new();
    for r in rows {
        let start_iso: String = r.get(6);
        if !date_from.is_empty() && !start_iso.is_empty() && start_iso.as_str() < date_from {
            continue;
        }
        if !date_to.is_empty() && !start_iso.is_empty() && start_iso.as_str() > date_to {
            continue;
        }
        let exam_id: String = r.get(0);
        let classes_raw: String = r.get(4);
        let target_classes: Vec<String> = classes_raw
            .split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        let deep_link_token =
            sign_deep_link(auth.tenant_id, &exam_id, "", DEFAULT_DEEP_LINK_TTL_SECS);
        schedules.push(json!({
            "id": exam_id,
            "title": r.get::<String, _>(1),
            "subject": r.get::<String, _>(2),
            "teacher_name": r.get::<String, _>(3),
            "target_classes": target_classes,
            "room_name": r.get::<String, _>(5),
            "scheduled_start_iso": start_iso,
            "scheduled_end_iso": r.get::<String, _>(7),
            "exambrowser_url": format!("https://{domain}/ujian/{exam_id}"),
            "apk_link_url": format!("https://{domain}/dl/app-debug.apk"),
            "deep_link_token": deep_link_token,
            "language": r.get::<String, _>(8),
            "scope": r.get::<String, _>(9),
        }));
    }

    let _ = sqlx::query(
        "INSERT INTO lms_pull_log (tenant_id, api_key_id, ip, rows_returned, date_from, date_to)
         VALUES ($1,$2,$3,$4,$5,$6)",
    )
    .bind(auth.tenant_id)
    .bind(auth.key_id)
    .bind(extract_client_ip(&headers))
    .bind(schedules.len() as i64)
    .bind(date_from)
    .bind(date_to)
    .execute(state.db.pool())
    .await;

    (
        StatusCode::OK,
        [("cache-control", "no-store")],
        Json(json!({
            "schema_version": "1.0",
            "school_id": school_code,
            "generated_at": Utc::now().to_rfc3339(),
            "schedules": schedules
        })),
    )
        .into_response()
}

/// GET /api/v1/admin/schools/:id/lms-key
pub async fn get_school_lms_key(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(school_id): Path<String>,
) -> Response {
    let auth = match authenticate_key(
        state.db.pool(),
        &headers,
        "/api/v1/admin/schools/lms-key",
        "admin:*",
    )
    .await
    {
        Ok(a) => a,
        Err(e) => return err_resp(e),
    };
    let Some(tid) = tenant_id_for_school_code(state.db.pool(), &school_id).await else {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({ "status": "ERROR", "message": "Sekolah tidak ditemukan." })),
        )
            .into_response();
    };
    if auth.owner_type != "dinas" && auth.tenant_id != tid {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({ "status": "ERROR", "message": "Cross-tenant akses ditolak." })),
        )
            .into_response();
    }
    let row = sqlx::query(
        "SELECT id, prefix, scopes, created_at, rotated_at, revoked_at, last_used_at, last_used_ip
         FROM api_keys WHERE tenant_id = $1 AND owner_type = 'lms' ORDER BY created_at DESC LIMIT 1",
    )
    .bind(tid)
    .fetch_optional(state.db.pool())
    .await;
    match row.ok().flatten() {
        Some(r) => (
            StatusCode::OK,
            Json(json!({
                "id": r.get::<Uuid, _>(0),
                "prefix": r.get::<String, _>(1),
                "scopes": r.get::<Vec<String>, _>(2),
                "created_at": r.get::<chrono::DateTime<Utc>, _>(3),
                "rotated_at": r.get::<Option<chrono::DateTime<Utc>>, _>(4),
                "revoked_at": r.get::<Option<chrono::DateTime<Utc>>, _>(5),
                "last_used_at": r.get::<Option<chrono::DateTime<Utc>>, _>(6),
                "last_used_ip": r.get::<Option<String>, _>(7),
            })),
        )
            .into_response(),
        None => (
            StatusCode::NOT_FOUND,
            Json(json!({ "status": "ERROR", "message": "LMS key belum ada." })),
        )
            .into_response(),
    }
}

/// POST /api/v1/admin/schools/:id/lms-key/rotate
pub async fn rotate_school_lms_key(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(school_id): Path<String>,
) -> Response {
    let auth = match authenticate_key(
        state.db.pool(),
        &headers,
        "/api/v1/admin/schools/lms-key/rotate",
        "admin:*",
    )
    .await
    {
        Ok(a) => a,
        Err(e) => return err_resp(e),
    };
    let Some(tid) = tenant_id_for_school_code(state.db.pool(), &school_id).await else {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({ "status": "ERROR", "message": "Sekolah tidak ditemukan." })),
        )
            .into_response();
    };
    if auth.owner_type != "dinas" && auth.tenant_id != tid {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({ "status": "ERROR", "message": "Cross-tenant akses ditolak." })),
        )
            .into_response();
    }

    let existing: Option<Uuid> = sqlx::query_scalar(
        "SELECT id FROM api_keys WHERE tenant_id = $1 AND owner_type = 'lms' ORDER BY created_at DESC LIMIT 1",
    )
    .bind(tid)
    .fetch_optional(state.db.pool())
    .await
    .ok()
    .flatten();

    let res = match existing {
        Some(kid) => rotate_api_key(state.db.pool(), kid).await,
        None => {
            create_api_key(
                state.db.pool(),
                "lms",
                &school_id,
                tid,
                vec!["lms:schedule:read".to_string()],
                None,
            )
            .await
        }
    };

    match res {
        Ok((meta, plaintext)) => {
            let _ = write_audit_log(
                state.db.pool(),
                &auth.owner_id,
                &auth.owner_type,
                tid,
                "lms_key.rotate",
                &meta.id.to_string(),
                json!({ "prefix": meta.prefix }),
                &extract_client_ip(&headers),
                &extract_user_agent(&headers),
            )
            .await;
            (
                StatusCode::OK,
                Json(json!({ "key": meta, "api_key": plaintext })),
            )
                .into_response()
        }
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "status": "ERROR", "message": e })),
        )
            .into_response(),
    }
}

/// POST /api/v1/admin/schools/:id/lms-key/revoke
pub async fn revoke_school_lms_key(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(school_id): Path<String>,
) -> Response {
    let auth = match authenticate_key(
        state.db.pool(),
        &headers,
        "/api/v1/admin/schools/lms-key/revoke",
        "admin:*",
    )
    .await
    {
        Ok(a) => a,
        Err(e) => return err_resp(e),
    };
    let Some(tid) = tenant_id_for_school_code(state.db.pool(), &school_id).await else {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({ "status": "ERROR", "message": "Sekolah tidak ditemukan." })),
        )
            .into_response();
    };
    if auth.owner_type != "dinas" && auth.tenant_id != tid {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({ "status": "ERROR", "message": "Cross-tenant akses ditolak." })),
        )
            .into_response();
    }
    let existing: Option<Uuid> = sqlx::query_scalar(
        "SELECT id FROM api_keys WHERE tenant_id = $1 AND owner_type = 'lms' AND revoked_at IS NULL LIMIT 1",
    )
    .bind(tid)
    .fetch_optional(state.db.pool())
    .await
    .ok()
    .flatten();
    let Some(kid) = existing else {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({ "status": "ERROR", "message": "Tidak ada LMS key aktif." })),
        )
            .into_response();
    };
    match revoke_api_key(state.db.pool(), kid).await {
        Ok(meta) => {
            let _ = write_audit_log(
                state.db.pool(),
                &auth.owner_id,
                &auth.owner_type,
                tid,
                "lms_key.revoke",
                &meta.id.to_string(),
                json!({ "prefix": meta.prefix }),
                &extract_client_ip(&headers),
                &extract_user_agent(&headers),
            )
            .await;
            (
                StatusCode::OK,
                Json(json!({ "status": "REVOKED", "key": meta })),
            )
                .into_response()
        }
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "status": "ERROR", "message": e })),
        )
            .into_response(),
    }
}
