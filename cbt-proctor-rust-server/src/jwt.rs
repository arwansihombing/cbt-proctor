use crate::routes::AppState;
use axum::{
    extract::State,
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use base64::{engine::general_purpose::STANDARD as BASE64, Engine};
use jsonwebtoken::{decode, encode, Algorithm, DecodingKey, EncodingKey, Header, Validation};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::Row;
use std::sync::Arc;
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JwtClaims {
    pub sub: String,
    pub user_id: String,
    pub tenant_id: Uuid,
    pub role: String,
    pub exp: usize,
}

#[derive(Debug, Deserialize)]
pub struct LoginRequest {
    #[serde(default)]
    pub nisn: String,
    #[serde(default)]
    pub username: String,
    pub password: String,
    #[serde(default)]
    pub device_model: String,
}

pub fn load_jwt_secret() -> Vec<u8> {
    std::env::var("JWT_SECRET")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "cbt-dev-only-jwt-secret-change-in-production".to_string())
        .into_bytes()
}

pub fn sign_jwt(
    user_id: &str,
    tenant_id: Uuid,
    role: &str,
    ttl_secs: u64,
) -> Result<String, String> {
    let exp = (chrono::Utc::now().timestamp() as u64).saturating_add(ttl_secs) as usize;
    let claims = JwtClaims {
        sub: user_id.to_string(),
        user_id: user_id.to_string(),
        tenant_id,
        role: role.to_string(),
        exp,
    };
    encode(
        &Header::new(Algorithm::HS256),
        &claims,
        &EncodingKey::from_secret(&load_jwt_secret()),
    )
    .map_err(|e| format!("jwt sign failed: {e}"))
}

pub fn verify_jwt(token: &str) -> Result<JwtClaims, String> {
    let mut validation = Validation::new(Algorithm::HS256);
    validation.validate_exp = true;
    decode::<JwtClaims>(
        token.trim(),
        &DecodingKey::from_secret(&load_jwt_secret()),
        &validation,
    )
    .map(|data| data.claims)
    .map_err(|e| format!("jwt invalid: {e}"))
}

#[allow(dead_code)]
pub fn extract_jwt_claims(headers: &HeaderMap) -> Option<JwtClaims> {
    let raw = headers.get("authorization")?.to_str().ok()?;
    let tok = raw
        .strip_prefix("Bearer ")
        .or_else(|| raw.strip_prefix("bearer "))?
        .trim();
    verify_jwt(tok).ok()
}

/// POST /api/v1/auth/login — Decision D3 login returning JWT + session_token + face_metric_b64 over TLS.
pub async fn auth_login(
    State(state): State<Arc<AppState>>,
    Json(req): Json<LoginRequest>,
) -> Response {
    let identifier = if !req.nisn.trim().is_empty() {
        req.nisn.trim().to_string()
    } else {
        req.username.trim().to_string()
    };
    if identifier.is_empty() || req.password.trim().is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(
                json!({ "status": "ERROR", "message": "NISN/username dan password wajib diisi." }),
            ),
        )
            .into_response();
    }

    let row = sqlx::query(
        "SELECT id, school_id, tenant_id, full_name, role, status, face_embedding_json, embedding_dim
         FROM users
         WHERE user_code = $1 OR email = $1
         LIMIT 1",
    )
    .bind(&identifier)
    .fetch_optional(state.db.pool())
    .await;

    let Some(r) = row.ok().flatten() else {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "status": "ERROR", "message": "Akun tidak ditemukan." })),
        )
            .into_response();
    };

    let user_id: String = r.get(0);
    let school_id: String = r.get(1);
    let tenant_id: Uuid = r.get(2);
    let full_name: String = r.get(3);
    let role: String = r.get(4);
    let status: String = r.get(5);
    let emb_json: String = r.get(6);
    let emb_dim: i64 = r.get(7);

    if status != "ACTIVE" {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({ "status": "ERROR", "message": "Akun tidak aktif." })),
        )
            .into_response();
    }

    // Check argon2id initial_password_hash if present (added in T13), else dev demo check
    let stored_hash: Option<String> = sqlx::query_scalar(
        "SELECT initial_password_hash FROM users WHERE id = $1 AND EXISTS (
            SELECT 1 FROM information_schema.columns
            WHERE table_name = 'users' AND column_name = 'initial_password_hash'
        )",
    )
    .bind(&user_id)
    .fetch_optional(state.db.pool())
    .await
    .ok()
    .flatten();

    let pw_ok = match stored_hash.filter(|h| !h.is_empty()) {
        Some(h) => crate::auth::verify_api_key(&req.password, &h),
        None => req.password == "password123" || req.password == identifier,
    };
    if !pw_ok {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "status": "ERROR", "message": "Password salah." })),
        )
            .into_response();
    }

    let access_token = match sign_jwt(&user_id, tenant_id, &role, 8 * 3600) {
        Ok(t) => t,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "status": "ERROR", "message": e })),
            )
                .into_response()
        }
    };

    let session_token = format!("tok_{}", crate::crypto::generate_random_hex(20));
    let session_id = Uuid::new_v4();
    let now = crate::db::now_ms();
    let _ = sqlx::query(
        "INSERT INTO sessions (session_token, session_id, school_id, tenant_id, student_id, student_name, mode, device_model, lock_status, violation_count, answered_count, last_seen_ms, created_at_ms)
         VALUES ($1,$2,$3,$4,$5,$6,'API_KEY',$7,'ACTIVE',0,0,$8,$8)",
    )
    .bind(&session_token)
    .bind(session_id)
    .bind(&school_id)
    .bind(tenant_id)
    .bind(&identifier)
    .bind(&full_name)
    .bind(req.device_model.trim())
    .bind(now)
    .execute(state.db.pool())
    .await;

    // Encode stored float32 embedding as little-endian bytes -> base64 per D3
    let face_metric_b64 = serde_json::from_str::<Vec<f32>>(&emb_json)
        .ok()
        .filter(|v| !v.is_empty())
        .map(|vec| {
            let mut bytes = Vec::with_capacity(vec.len() * 4);
            for f in vec {
                bytes.extend_from_slice(&f.to_le_bytes());
            }
            BASE64.encode(bytes)
        });
    let face_version = if emb_dim >= 512 {
        "arcface_512"
    } else {
        "legacy_128"
    };

    (
        StatusCode::OK,
        [("cache-control", "no-store")],
        Json(json!({
            "access_token": access_token,
            "session_token": session_token,
            "session_id": session_id,
            "user_id": user_id,
            "tenant_id": tenant_id,
            "role": role,
            "display_name": full_name,
            "face_metric_b64": face_metric_b64,
            "face_version": face_version,
            "dim": emb_dim
        })),
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jwt_sign_and_verify_roundtrip() {
        let tid = Uuid::new_v4();
        let tok = sign_jwt("USR-1", tid, "STUDENT", 300).unwrap();
        let claims = verify_jwt(&tok).unwrap();
        assert_eq!(claims.user_id, "USR-1");
        assert_eq!(claims.tenant_id, tid);
        assert_eq!(claims.role, "STUDENT");
        assert!(verify_jwt(&format!("{tok}x")).is_err());
    }
}
