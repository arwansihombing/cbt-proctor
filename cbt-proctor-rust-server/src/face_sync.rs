use crate::crypto::{decrypt_with_kek, encrypt_with_kek, load_kek};
use crate::face::cosine_similarity;
use crate::jwt::extract_jwt_claims;
use crate::routes::AppState;
use axum::{
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use base64::{engine::general_purpose::STANDARD as BASE64, Engine};
use serde::Deserialize;
use serde_json::json;
use sqlx::Row;
use std::sync::Arc;

pub const ARCFACE_MATCH_THRESHOLD: f32 = 0.60;

#[derive(Debug, Deserialize)]
pub struct StoreFaceMetricRequest {
    pub face_metric_b64: String,
    #[serde(default = "default_version")]
    pub face_version: String,
    #[serde(default = "default_dim")]
    pub dim: i32,
}

fn default_version() -> String {
    "arcface_512".to_string()
}

fn default_dim() -> i32 {
    512
}

pub fn encrypt_face_metric_b64(metric_b64: &str) -> Result<Vec<u8>, String> {
    let raw = BASE64
        .decode(metric_b64.trim())
        .map_err(|e| format!("Invalid base64 face metric: {e}"))?;
    if raw.len() != 128 * 4 && raw.len() != 192 * 4 && raw.len() != 512 * 4 {
        return Err(format!(
            "Invalid face metric byte length: {} (expected 512, 768, or 2048)",
            raw.len()
        ));
    }
    let kek = load_kek("FACE_KEK");
    encrypt_with_kek(&kek, &raw)
}

pub fn decrypt_face_metric_b64(encrypted: &[u8]) -> Result<String, String> {
    let kek = load_kek("FACE_KEK");
    let raw = decrypt_with_kek(&kek, encrypted)?;
    Ok(BASE64.encode(raw))
}

#[allow(dead_code)]
pub fn verify_face_local_threshold(
    stored: &[f32],
    candidate: &[f32],
    threshold: f32,
) -> Result<(bool, f32), String> {
    let sim = cosine_similarity(stored, candidate)?;
    Ok((sim >= threshold, sim))
}

/// POST /api/v1/admin/users/:id/face-metric — stores FACE_KEK encrypted embedding (SEC-41).
pub async fn store_user_face_metric(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(user_id): Path<String>,
    Json(req): Json<StoreFaceMetricRequest>,
) -> Response {
    let auth = match crate::auth::authenticate_key(
        state.db.pool(),
        &headers,
        "/api/v1/admin/users/face-metric",
        "admin:*",
    )
    .await
    {
        Ok(a) => a,
        Err(e) => {
            return (
                e.0,
                Json(json!({ "status": "ERROR", "code": e.1, "message": e.2 })),
            )
                .into_response()
        }
    };

    let enc = match encrypt_face_metric_b64(&req.face_metric_b64) {
        Ok(b) => b,
        Err(e) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "status": "ERROR", "message": e })),
            )
                .into_response()
        }
    };
    let res = sqlx::query(
        "UPDATE users SET face_metric_encrypted = $1, face_version = $2, face_dim = $3
         WHERE id = $4 AND (tenant_id = $5 OR $6 = 'dinas')",
    )
    .bind(enc)
    .bind(req.face_version.trim())
    .bind(req.dim)
    .bind(&user_id)
    .bind(auth.tenant_id)
    .bind(&auth.owner_type)
    .execute(state.db.pool())
    .await;

    match res {
        Ok(r) if r.rows_affected() > 0 => (
            StatusCode::OK,
            Json(json!({ "status": "STORED", "face_version": req.face_version, "dim": req.dim })),
        )
            .into_response(),
        Ok(_) => (
            StatusCode::NOT_FOUND,
            Json(json!({ "status": "ERROR", "message": "User tidak ditemukan." })),
        )
            .into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "status": "ERROR", "message": e.to_string() })),
        )
            .into_response(),
    }
}

/// D3 / T18: GET /api/v1/exam/session/:session_id/face
/// Requires Authorization: Bearer <JWT> + X-Session-Token bound to authenticated user.
pub async fn get_session_face_metric(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(session_ref): Path<String>,
) -> Response {
    let Some(claims) = extract_jwt_claims(&headers) else {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "status": "ERROR", "code": "INVALID_JWT", "message": "Bearer JWT wajib valid." })),
        )
            .into_response();
    };
    let Some(hdr_tok) = headers
        .get("x-session-token")
        .and_then(|v| v.to_str().ok())
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
    else {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "status": "ERROR", "code": "MISSING_SESSION", "message": "X-Session-Token wajib dikirim." })),
        )
            .into_response();
    };
    if hdr_tok != session_ref.trim() {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({ "status": "ERROR", "code": "SESSION_MISMATCH", "message": "Session header tidak cocok." })),
        )
            .into_response();
    }

    let row = sqlx::query(
        "SELECT s.student_id, s.tenant_id, u.id, u.face_metric_encrypted, u.face_version, u.face_dim, u.face_embedding_json
         FROM sessions s
         LEFT JOIN users u ON u.user_code = s.student_id AND u.tenant_id = s.tenant_id
         WHERE s.session_token = $1 OR s.session_id::text = $1",
    )
    .bind(session_ref.trim())
    .fetch_optional(state.db.pool())
    .await;

    let Some(r) = row.ok().flatten() else {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({ "status": "ERROR", "message": "Sesi tidak ditemukan." })),
        )
            .into_response();
    };
    let sess_tenant: uuid::Uuid = r.get(1);
    let user_id: Option<String> = r.get(2);
    if sess_tenant != claims.tenant_id
        || user_id
            .as_deref()
            .map(|u| u != claims.user_id)
            .unwrap_or(false)
    {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({ "status": "ERROR", "code": "SESSION_NOT_OWNED", "message": "Sesi bukan milik user ini." })),
        )
            .into_response();
    }

    let enc: Option<Vec<u8>> = r.get(3);
    let version: String = r.get(4);
    let dim: i32 = r.get(5);
    let emb_json: Option<String> = r.get(6);

    let (face_metric_b64, eff_ver, eff_dim) = if let Some(blob) = enc {
        match decrypt_face_metric_b64(&blob) {
            Ok(b64) => (Some(b64), version, dim),
            Err(_) => (None, version, dim),
        }
    } else if let Some(vec) = emb_json
        .and_then(|j| serde_json::from_str::<Vec<f32>>(&j).ok())
        .filter(|v| !v.is_empty())
    {
        let mut bytes = Vec::with_capacity(vec.len() * 4);
        for f in &vec {
            bytes.extend_from_slice(&f.to_le_bytes());
        }
        (
            Some(BASE64.encode(bytes)),
            if vec.len() >= 512 {
                "arcface_512".into()
            } else {
                "legacy_128".into()
            },
            vec.len() as i32,
        )
    } else {
        (None, version, dim)
    };

    (
        StatusCode::OK,
        [("cache-control", "no-store")],
        Json(json!({
            "face_metric_b64": face_metric_b64,
            "face_version": eff_ver,
            "dim": eff_dim,
            "threshold": ARCFACE_MATCH_THRESHOLD
        })),
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sec41_face_metric_encrypt_roundtrip_and_dim_check() {
        let vec512: Vec<f32> = (0..512).map(|i| (i as f32) * 0.001).collect();
        let mut raw = Vec::with_capacity(512 * 4);
        for f in &vec512 {
            raw.extend_from_slice(&f.to_le_bytes());
        }
        let b64 = BASE64.encode(&raw);
        let enc = encrypt_face_metric_b64(&b64).unwrap();
        assert_ne!(enc, raw);
        let dec = decrypt_face_metric_b64(&enc).unwrap();
        assert_eq!(dec, b64);
        assert!(encrypt_face_metric_b64(&BASE64.encode([1u8; 16])).is_err());
    }

    #[test]
    fn sec43_sec44_local_threshold_060() {
        let a: Vec<f32> = (0..128)
            .map(|i| if i % 2 == 0 { 1.0 } else { 0.0 })
            .collect();
        let same = a.clone();
        let diff: Vec<f32> = (0..128)
            .map(|i| if i % 2 == 1 { 1.0 } else { 0.0 })
            .collect();
        assert!(
            verify_face_local_threshold(&a, &same, ARCFACE_MATCH_THRESHOLD)
                .unwrap()
                .0
        );
        assert!(
            !verify_face_local_threshold(&a, &diff, ARCFACE_MATCH_THRESHOLD)
                .unwrap()
                .0
        );
    }
}
