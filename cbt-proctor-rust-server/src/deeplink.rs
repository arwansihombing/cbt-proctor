use crate::routes::AppState;
use axum::{
    extract::State,
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::Sha256;
use std::sync::Arc;
use uuid::Uuid;

type HmacSha256 = Hmac<Sha256>;

#[allow(dead_code)]
pub const DEFAULT_DEEP_LINK_TTL_SECS: i64 = 300; // 5 min

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeepLinkClaims {
    pub tenant_id: Uuid,
    pub exam_id: String,
    pub student_hint: String,
    pub exp: i64,
}

#[derive(Debug, Deserialize)]
pub struct ValidateDeepLinkRequest {
    pub token: String,
    pub exam_id: String,
    pub tenant_id: Uuid,
}

fn load_lms_secret() -> Vec<u8> {
    std::env::var("LMS_SECRET")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "cbt-dev-only-lms-secret-change-in-production".to_string())
        .into_bytes()
}

fn compute_hmac_hex(message: &str) -> String {
    let mut mac = HmacSha256::new_from_slice(&load_lms_secret()).expect("hmac key valid");
    mac.update(message.as_bytes());
    hex::encode(mac.finalize().into_bytes())
}

/// Signs `tenant_id|exam_id|student_hint|exp` with HMAC-SHA256 using `LMS_SECRET`.
#[allow(dead_code)]
pub fn sign_deep_link(tenant_id: Uuid, exam_id: &str, student_hint: &str, ttl_secs: i64) -> String {
    let exp = chrono::Utc::now().timestamp() + ttl_secs;
    let payload = format!(
        "{}|{}|{}|{}",
        tenant_id,
        exam_id.trim(),
        student_hint.trim(),
        exp
    );
    let sig = compute_hmac_hex(&payload);
    let raw = format!("{payload}|{sig}");
    URL_SAFE_NO_PAD.encode(raw.as_bytes())
}

/// Verifies HMAC signature, expiry, exam_id, and tenant_id binding (constant-time).
pub fn verify_deep_link(
    token: &str,
    expected_exam_id: &str,
    expected_tenant_id: Uuid,
) -> Result<DeepLinkClaims, &'static str> {
    let decoded = URL_SAFE_NO_PAD
        .decode(token.trim())
        .map_err(|_| "INVALID_ENCODING")?;
    let text = String::from_utf8(decoded).map_err(|_| "INVALID_UTF8")?;
    let parts: Vec<&str> = text.split('|').collect();
    if parts.len() != 5 {
        return Err("INVALID_FORMAT");
    }
    let payload = format!("{}|{}|{}|{}", parts[0], parts[1], parts[2], parts[3]);
    let expected_sig = compute_hmac_hex(&payload);
    if !crate::crypto::constant_time_eq(&expected_sig, parts[4]) {
        return Err("INVALID_SIGNATURE");
    }

    let tenant_id = Uuid::parse_str(parts[0]).map_err(|_| "INVALID_TENANT")?;
    let exam_id = parts[1].to_string();
    let student_hint = parts[2].to_string();
    let exp: i64 = parts[3].parse().map_err(|_| "INVALID_EXP")?;

    if chrono::Utc::now().timestamp() > exp {
        return Err("TOKEN_EXPIRED");
    }
    if exam_id != expected_exam_id.trim() {
        return Err("EXAM_MISMATCH");
    }
    if tenant_id != expected_tenant_id {
        return Err("TENANT_MISMATCH");
    }

    Ok(DeepLinkClaims {
        tenant_id,
        exam_id,
        student_hint,
        exp,
    })
}

/// POST /api/v1/lms/deep-link/validate
pub async fn validate_deep_link_endpoint(
    State(state): State<Arc<AppState>>,
    Json(req): Json<ValidateDeepLinkRequest>,
) -> Response {
    let claims = match verify_deep_link(&req.token, &req.exam_id, req.tenant_id) {
        Ok(c) => c,
        Err(code) => return (
            StatusCode::FORBIDDEN,
            Json(json!({ "status": "ERROR", "code": code, "message": "Deep link token ditolak." })),
        )
            .into_response(),
    };

    // Confirm exam exists & is published
    let status_opt: Option<String> = sqlx::query_scalar("SELECT status FROM exams WHERE id = $1")
        .bind(&claims.exam_id)
        .fetch_optional(state.db.pool())
        .await
        .ok()
        .flatten();
    if status_opt.as_deref() != Some("published") {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({ "status": "ERROR", "code": "EXAM_NOT_PUBLISHED", "message": "Ujian belum dipublikasikan." })),
        )
            .into_response();
    }

    (
        StatusCode::OK,
        Json(json!({ "status": "VALID", "claims": claims })),
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sec36_sec37_sec38_sec39_deep_link_hmac() {
        let t1 = Uuid::new_v4();
        let t2 = Uuid::new_v4();

        // SEC-36: valid
        let tok = sign_deep_link(
            t1,
            "EX-2026-MTK-01",
            "202600123",
            DEFAULT_DEEP_LINK_TTL_SECS,
        );
        let ok = verify_deep_link(&tok, "EX-2026-MTK-01", t1).unwrap();
        assert_eq!(ok.student_hint, "202600123");

        // SEC-37: expired
        let expired = sign_deep_link(t1, "EX-2026-MTK-01", "202600123", -10);
        assert_eq!(
            verify_deep_link(&expired, "EX-2026-MTK-01", t1).unwrap_err(),
            "TOKEN_EXPIRED"
        );

        // SEC-38: tampered
        let mut raw = URL_SAFE_NO_PAD.decode(&tok).unwrap();
        raw[0] ^= 0x01;
        let bad = URL_SAFE_NO_PAD.encode(raw);
        assert!(verify_deep_link(&bad, "EX-2026-MTK-01", t1).is_err());

        // SEC-39: wrong tenant
        assert_eq!(
            verify_deep_link(&tok, "EX-2026-MTK-01", t2).unwrap_err(),
            "TENANT_MISMATCH"
        );
    }
}
