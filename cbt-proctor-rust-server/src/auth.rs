use argon2::{
    password_hash::{rand_core::OsRng, PasswordHash, PasswordHasher, PasswordVerifier, SaltString},
    Algorithm, Argon2, Params, Version,
};
use axum::http::{HeaderMap, StatusCode};
use chrono::{DateTime, Utc};
use rand::RngCore;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::{postgres::PgRow, PgPool, Row};
use std::collections::{HashMap, VecDeque};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use uuid::Uuid;

pub const TENANT_DINAS_ID: &str = "00000000-0000-4000-8000-000000000001";
pub const TENANT_SMAN1_ID: &str = "00000000-0000-4000-8000-000000000101";
pub const TENANT_SMKTEK_ID: &str = "00000000-0000-4000-8000-000000000102";

#[derive(Debug, Clone)]
pub struct AuthenticatedKey {
    pub key_id: Uuid,
    pub owner_type: String,
    pub owner_id: String,
    pub tenant_id: Uuid,
    #[allow(dead_code)]
    pub prefix: String,
    pub scopes: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApiKeyPublic {
    pub id: Uuid,
    pub owner_type: String,
    pub owner_id: String,
    pub tenant_id: Uuid,
    #[allow(dead_code)]
    pub prefix: String,
    pub scopes: Vec<String>,
    pub created_at: DateTime<Utc>,
    pub rotated_at: Option<DateTime<Utc>>,
    pub revoked_at: Option<DateTime<Utc>>,
    pub last_used_at: Option<DateTime<Utc>>,
    pub last_used_ip: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct CreateApiKeyRequest {
    pub owner_type: String,
    pub owner_id: String,
    pub tenant_id: Option<Uuid>,
    pub scopes: Vec<String>,
    pub custom_prefix: Option<String>,
}

fn argon2_instance() -> Argon2<'static> {
    let params = Params::new(19456, 2, 1, None).expect("valid argon2 params");
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
}

pub fn key_prefix(plaintext: &str) -> String {
    plaintext.trim().chars().take(12).collect()
}

pub fn hash_api_key(plaintext: &str) -> Result<String, String> {
    let salt = SaltString::generate(&mut OsRng);
    argon2_instance()
        .hash_password(plaintext.trim().as_bytes(), &salt)
        .map(|h| h.to_string())
        .map_err(|e| format!("argon2 hash failed: {e}"))
}

pub fn verify_api_key(plaintext: &str, phc_hash: &str) -> bool {
    let Ok(parsed) = PasswordHash::new(phc_hash) else {
        return false;
    };
    argon2_instance()
        .verify_password(plaintext.trim().as_bytes(), &parsed)
        .is_ok()
}

pub fn generate_scoped_api_key(owner_type: &str, custom_prefix: Option<&str>) -> String {
    let mut raw = [0u8; 20];
    rand::thread_rng().fill_bytes(&mut raw);
    let rand_hex = hex::encode(raw);
    let lead = match custom_prefix.map(|s| s.trim()).filter(|s| !s.is_empty()) {
        Some(p) => p.to_string(),
        None => match owner_type {
            "school" => "sch_live_".to_string(),
            "teacher" => "guru_live_".to_string(),
            "lms" => "lms_sched_".to_string(),
            "proctor" => "proctor_".to_string(),
            "dinas" => "admin_dinas_".to_string(),
            _ => "cbt_live_".to_string(),
        },
    };
    format!("{lead}{rand_hex}")
}

/// Supports exact match and trailing wildcard matching (`admin:*`, `teacher:exam:*`, `*`).
pub fn has_scope(scopes: &[String], required: &str) -> bool {
    scopes.iter().any(|s| {
        if s == "*" || s == required {
            return true;
        }
        if let Some(prefix) = s.strip_suffix('*') {
            return required.starts_with(prefix);
        }
        false
    })
}

/// Thread-safe sliding-window per-key rate limiter (60 rpm default, 600 rpm on `/proctor/*`).
#[derive(Default)]
pub struct RateLimiter {
    windows: Mutex<HashMap<String, VecDeque<Instant>>>,
}

impl RateLimiter {
    pub fn check_and_record(&self, key_bucket: &str, limit_rpm: usize) -> bool {
        let now = Instant::now();
        let cutoff = Duration::from_secs(60);
        let mut map = self.windows.lock().unwrap();
        let q = map.entry(key_bucket.to_string()).or_default();
        while let Some(&front) = q.front() {
            if now.duration_since(front) > cutoff {
                q.pop_front();
            } else {
                break;
            }
        }
        if q.len() >= limit_rpm {
            return false;
        }
        q.push_back(now);
        true
    }

    #[cfg(test)]
    pub fn clear(&self) {
        self.windows.lock().unwrap().clear();
    }
}

pub fn global_rate_limiter() -> &'static RateLimiter {
    static LIMITER: OnceLock<RateLimiter> = OnceLock::new();
    LIMITER.get_or_init(RateLimiter::default)
}

pub fn rate_limit_for_path(path: &str) -> usize {
    if path.starts_with("/api/v1/proctor/") {
        600
    } else {
        60
    }
}

pub fn extract_api_key_header(headers: &HeaderMap) -> Option<String> {
    for name in [
        "x-admin-key",
        "x-teacher-api-key",
        "x-lms-api-key",
        "x-api-key",
        "x-school-api-key",
    ] {
        if let Some(val) = headers.get(name).and_then(|v| v.to_str().ok()) {
            let trimmed = val.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_string());
            }
        }
    }
    None
}

pub fn extract_client_ip(headers: &HeaderMap) -> String {
    headers
        .get("x-forwarded-for")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.split(',').next())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "127.0.0.1".to_string())
}

pub fn extract_user_agent(headers: &HeaderMap) -> String {
    headers
        .get("user-agent")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .chars()
        .take(200)
        .collect()
}

pub async fn authenticate_key(
    pool: &PgPool,
    headers: &HeaderMap,
    path: &str,
    required_scope: &str,
) -> Result<AuthenticatedKey, (StatusCode, &'static str, &'static str)> {
    let raw_key = extract_api_key_header(headers).ok_or((
        StatusCode::UNAUTHORIZED,
        "MISSING_API_KEY",
        "API key wajib dikirim.",
    ))?;
    authenticate_raw_key(pool, &raw_key, headers, path, required_scope).await
}

pub async fn authenticate_raw_key(
    pool: &PgPool,
    raw_key: &str,
    headers: &HeaderMap,
    path: &str,
    required_scope: &str,
) -> Result<AuthenticatedKey, (StatusCode, &'static str, &'static str)> {
    let prefix = key_prefix(raw_key);
    let rows = sqlx::query(
        "SELECT id, owner_type, owner_id, tenant_id, prefix, hash, scopes
         FROM api_keys
         WHERE prefix = $1 AND revoked_at IS NULL",
    )
    .bind(&prefix)
    .fetch_all(pool)
    .await
    .map_err(|_| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            "DB_ERROR",
            "Gagal memvalidasi API key.",
        )
    })?;

    let mut matched: Option<AuthenticatedKey> = None;
    for r in rows {
        let hash: String = r.get(5);
        if verify_api_key(raw_key, &hash) {
            matched = Some(AuthenticatedKey {
                key_id: r.get(0),
                owner_type: r.get(1),
                owner_id: r.get(2),
                tenant_id: r.get(3),
                prefix: r.get(4),
                scopes: r.get(6),
            });
            break;
        }
    }

    let auth = matched.ok_or((
        StatusCode::UNAUTHORIZED,
        "INVALID_API_KEY",
        "API key tidak valid atau telah dicabut.",
    ))?;

    if !has_scope(&auth.scopes, required_scope) {
        return Err((
            StatusCode::FORBIDDEN,
            "INSUFFICIENT_SCOPE",
            "API key tidak memiliki scope untuk endpoint ini.",
        ));
    }

    let limit = rate_limit_for_path(path);
    let bucket = format!(
        "{}:{}",
        auth.key_id,
        if limit == 600 { "proctor" } else { "std" }
    );
    if !global_rate_limiter().check_and_record(&bucket, limit) {
        return Err((
            StatusCode::TOO_MANY_REQUESTS,
            "RATE_LIMITED",
            "Batas permintaan API key terlampaui.",
        ));
    }

    let ip = extract_client_ip(headers);
    let _ =
        sqlx::query("UPDATE api_keys SET last_used_at = NOW(), last_used_ip = $1 WHERE id = $2")
            .bind(&ip)
            .bind(auth.key_id)
            .execute(pool)
            .await;

    Ok(auth)
}

#[allow(clippy::too_many_arguments)]
pub async fn write_audit_log(
    pool: &PgPool,
    actor_id: &str,
    actor_type: &str,
    tenant_id: Uuid,
    action: &str,
    target: &str,
    meta: Value,
    ip: &str,
    ua: &str,
) -> Result<(), String> {
    sqlx::query(
        "INSERT INTO audit_log (actor_id, actor_type, tenant_id, action, target, meta, ip, ua)
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8)",
    )
    .bind(actor_id)
    .bind(actor_type)
    .bind(tenant_id)
    .bind(action)
    .bind(target)
    .bind(meta)
    .bind(ip)
    .bind(ua)
    .execute(pool)
    .await
    .map_err(|e| e.to_string())?;
    Ok(())
}

#[allow(dead_code)]
pub async fn tenant_id_for_school_code(pool: &PgPool, school_code: &str) -> Option<Uuid> {
    sqlx::query_scalar("SELECT id FROM tenants WHERE code = $1")
        .bind(school_code)
        .fetch_optional(pool)
        .await
        .ok()
        .flatten()
}

pub async fn school_code_for_tenant_id(pool: &PgPool, tenant_id: Uuid) -> Option<String> {
    sqlx::query_scalar("SELECT code FROM tenants WHERE id = $1")
        .bind(tenant_id)
        .fetch_optional(pool)
        .await
        .ok()
        .flatten()
}

/// Idempotently backfills demo API keys with argon2id hashes (never stores plaintext!).
pub async fn seed_demo_api_keys(pool: &PgPool) -> Result<(), String> {
    let existing_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM api_keys")
        .fetch_one(pool)
        .await
        .map_err(|e| e.to_string())?;
    if existing_count > 0 {
        return Ok(());
    }

    let dinas = Uuid::parse_str(TENANT_DINAS_ID).unwrap();
    let sman1 = Uuid::parse_str(TENANT_SMAN1_ID).unwrap();
    let smktek = Uuid::parse_str(TENANT_SMKTEK_ID).unwrap();

    let seeds: Vec<(&str, &str, Uuid, &str, Vec<&str>)> = vec![
        (
            "school",
            "SCH-SMAN1",
            sman1,
            "sch_live_sman1_demo_2026",
            vec!["exam:session:*", "exam:chunk:*", "proctor:alert:*"],
        ),
        (
            "school",
            "SCH-SMKTEK",
            smktek,
            "sch_live_smktek_demo_2026",
            vec!["exam:session:*", "exam:chunk:*", "proctor:alert:*"],
        ),
        (
            "lms",
            "SCH-SMAN1",
            sman1,
            "lms_sched_sman1_2026",
            vec!["lms:schedule:read"],
        ),
        (
            "lms",
            "SCH-SMKTEK",
            smktek,
            "lms_sched_smktek_2026",
            vec!["lms:schedule:read"],
        ),
        (
            "proctor",
            "SCH-SMAN1",
            sman1,
            "PROCTOR-2026-99",
            vec!["proctor:alert:*", "proctor:unlock:*"],
        ),
        (
            "teacher",
            "USR-GURU-1",
            sman1,
            "guru_live_hendra_2026",
            vec![
                "teacher:exam:read",
                "teacher:exam:write",
                "teacher:question_bank:read",
                "teacher:question_bank:write",
                "teacher:ai_keys:*",
            ],
        ),
        (
            "teacher",
            "USR-GURU-2",
            sman1,
            "guru_live_lestari_2026",
            vec![
                "teacher:exam:read",
                "teacher:exam:write",
                "teacher:question_bank:read",
                "teacher:question_bank:write",
                "teacher:ai_keys:*",
            ],
        ),
        (
            "school",
            "ADMIN-SMAN1",
            sman1,
            "admin_live_sman1_2026",
            vec!["admin:*", "proctor:unlock:*", "teacher:*"],
        ),
        (
            "school",
            "ADMIN-SMKTEK",
            smktek,
            "admin_live_smktek_2026",
            vec!["admin:*", "proctor:unlock:*", "teacher:*"],
        ),
        (
            "dinas",
            "SUPER-ADMIN-DINAS",
            dinas,
            "admin_live_dinas_2026",
            vec!["admin:*", "dinas:*", "proctor:unlock:*"],
        ),
    ];

    for (owner_type, owner_id, tenant_id, plain, scopes) in seeds {
        let id = Uuid::new_v4();
        let prefix = key_prefix(plain);
        let hash = hash_api_key(plain)?;
        let scope_vec: Vec<String> = scopes.into_iter().map(|s| s.to_string()).collect();
        sqlx::query(
            "INSERT INTO api_keys (id, owner_type, owner_id, tenant_id, prefix, hash, scopes)
             VALUES ($1,$2,$3,$4,$5,$6,$7)",
        )
        .bind(id)
        .bind(owner_type)
        .bind(owner_id)
        .bind(tenant_id)
        .bind(prefix)
        .bind(hash)
        .bind(scope_vec)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
    }

    let _ = write_audit_log(
        pool,
        "system",
        "system",
        dinas,
        "api_keys.backfill",
        "api_keys",
        json!({ "count": 10 }),
        "127.0.0.1",
        "bootstrap",
    )
    .await;

    Ok(())
}

pub async fn create_api_key(
    pool: &PgPool,
    owner_type: &str,
    owner_id: &str,
    tenant_id: Uuid,
    scopes: Vec<String>,
    custom_prefix: Option<&str>,
) -> Result<(ApiKeyPublic, String), String> {
    let id = Uuid::new_v4();
    let plaintext = generate_scoped_api_key(owner_type, custom_prefix);
    let prefix = key_prefix(&plaintext);
    let hash = hash_api_key(&plaintext)?;

    let row = sqlx::query(
        "INSERT INTO api_keys (id, owner_type, owner_id, tenant_id, prefix, hash, scopes)
         VALUES ($1,$2,$3,$4,$5,$6,$7)
         RETURNING id, owner_type, owner_id, tenant_id, prefix, scopes, created_at, rotated_at, revoked_at, last_used_at, last_used_ip",
    )
    .bind(id)
    .bind(owner_type)
    .bind(owner_id)
    .bind(tenant_id)
    .bind(&prefix)
    .bind(&hash)
    .bind(&scopes)
    .fetch_one(pool)
    .await
    .map_err(|e| e.to_string())?;

    Ok((parse_api_key_row(&row), plaintext))
}

pub async fn list_api_keys(
    pool: &PgPool,
    tenant_filter: Option<Uuid>,
    owner_type_filter: Option<&str>,
) -> Result<Vec<ApiKeyPublic>, String> {
    let rows = match (tenant_filter, owner_type_filter) {
        (Some(tid), Some(ot)) => {
            sqlx::query(
                "SELECT id, owner_type, owner_id, tenant_id, prefix, scopes, created_at, rotated_at, revoked_at, last_used_at, last_used_ip
                 FROM api_keys WHERE tenant_id = $1 AND owner_type = $2 ORDER BY created_at DESC",
            )
            .bind(tid)
            .bind(ot)
            .fetch_all(pool)
            .await
        }
        (Some(tid), None) => {
            sqlx::query(
                "SELECT id, owner_type, owner_id, tenant_id, prefix, scopes, created_at, rotated_at, revoked_at, last_used_at, last_used_ip
                 FROM api_keys WHERE tenant_id = $1 ORDER BY created_at DESC",
            )
            .bind(tid)
            .fetch_all(pool)
            .await
        }
        (None, Some(ot)) => {
            sqlx::query(
                "SELECT id, owner_type, owner_id, tenant_id, prefix, scopes, created_at, rotated_at, revoked_at, last_used_at, last_used_ip
                 FROM api_keys WHERE owner_type = $1 ORDER BY created_at DESC",
            )
            .bind(ot)
            .fetch_all(pool)
            .await
        }
        (None, None) => {
            sqlx::query(
                "SELECT id, owner_type, owner_id, tenant_id, prefix, scopes, created_at, rotated_at, revoked_at, last_used_at, last_used_ip
                 FROM api_keys ORDER BY created_at DESC",
            )
            .fetch_all(pool)
            .await
        }
    }
    .map_err(|e| e.to_string())?;

    Ok(rows.iter().map(parse_api_key_row).collect())
}

pub async fn rotate_api_key(pool: &PgPool, id: Uuid) -> Result<(ApiKeyPublic, String), String> {
    let owner_type: String = sqlx::query_scalar("SELECT owner_type FROM api_keys WHERE id = $1")
        .bind(id)
        .fetch_optional(pool)
        .await
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "API key tidak ditemukan".to_string())?;

    let plaintext = generate_scoped_api_key(&owner_type, None);
    let prefix = key_prefix(&plaintext);
    let hash = hash_api_key(&plaintext)?;

    let row = sqlx::query(
        "UPDATE api_keys
         SET prefix = $1, hash = $2, rotated_at = NOW(), revoked_at = NULL
         WHERE id = $3
         RETURNING id, owner_type, owner_id, tenant_id, prefix, scopes, created_at, rotated_at, revoked_at, last_used_at, last_used_ip",
    )
    .bind(&prefix)
    .bind(&hash)
    .bind(id)
    .fetch_one(pool)
    .await
    .map_err(|e| e.to_string())?;

    Ok((parse_api_key_row(&row), plaintext))
}

pub async fn revoke_api_key(pool: &PgPool, id: Uuid) -> Result<ApiKeyPublic, String> {
    let row = sqlx::query(
        "UPDATE api_keys
         SET revoked_at = NOW()
         WHERE id = $1
         RETURNING id, owner_type, owner_id, tenant_id, prefix, scopes, created_at, rotated_at, revoked_at, last_used_at, last_used_ip",
    )
    .bind(id)
    .fetch_optional(pool)
    .await
    .map_err(|e| e.to_string())?
    .ok_or_else(|| "API key tidak ditemukan".to_string())?;

    Ok(parse_api_key_row(&row))
}

fn parse_api_key_row(r: &PgRow) -> ApiKeyPublic {
    ApiKeyPublic {
        id: r.get(0),
        owner_type: r.get(1),
        owner_id: r.get(2),
        tenant_id: r.get(3),
        prefix: r.get(4),
        scopes: r.get(5),
        created_at: r.get(6),
        rotated_at: r.get(7),
        revoked_at: r.get(8),
        last_used_at: r.get(9),
        last_used_ip: r.get(10),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scope_wildcard_matching() {
        let scopes = vec!["teacher:exam:*".into(), "lms:schedule:read".into()];
        assert!(has_scope(&scopes, "teacher:exam:read"));
        assert!(has_scope(&scopes, "teacher:exam:write"));
        assert!(has_scope(&scopes, "lms:schedule:read"));
        assert!(!has_scope(&scopes, "admin:api_keys:write"));
        assert!(!has_scope(&scopes, "lms:data:push"));
    }

    #[test]
    fn argon2id_roundtrip_and_prefix() {
        let plain = "guru_live_test_1234567890";
        assert_eq!(key_prefix(plain).len(), 12);
        let h = hash_api_key(plain).unwrap();
        assert!(h.starts_with("$argon2id$"));
        assert!(verify_api_key(plain, &h));
        assert!(!verify_api_key("wrong_key", &h));
    }

    #[test]
    fn rate_limiter_blocks_after_limit() {
        let rl = RateLimiter::default();
        rl.clear();
        for _ in 0..5 {
            assert!(rl.check_and_record("k1", 5));
        }
        assert!(!rl.check_and_record("k1", 5));
    }

    #[tokio::test]
    async fn sec01_sec02_sec03_lifecycle_rotate_revoke_scope() {
        let url = std::env::var("DATABASE_URL")
            .unwrap_or_else(|_| "postgres://postgres:test@localhost:5432/cbt".to_string());
        let db = crate::db::ServerDb::connect(&url).await.unwrap();
        let pool = db.pool();
        let sman1 = Uuid::parse_str(TENANT_SMAN1_ID).unwrap();

        // Create temporary teacher key & LMS key
        let (tkey_meta, tkey_plain) = create_api_key(
            pool,
            "teacher",
            "TEST-GURU-T1",
            sman1,
            vec!["teacher:exam:read".into()],
            None,
        )
        .await
        .unwrap();

        let headers = HeaderMap::new();
        assert!(authenticate_raw_key(
            pool,
            &tkey_plain,
            &headers,
            "/api/v1/teacher/exams",
            "teacher:exam:read"
        )
        .await
        .is_ok());
        // SEC-03: scope violation -> 403
        let err = authenticate_raw_key(
            pool,
            &tkey_plain,
            &headers,
            "/api/v1/admin/api-keys",
            "admin:api_keys:read",
        )
        .await
        .unwrap_err();
        assert_eq!(err.0, StatusCode::FORBIDDEN);

        // SEC-01: rotate -> old 401, new 200
        let (_, new_plain) = rotate_api_key(pool, tkey_meta.id).await.unwrap();
        let old_res = authenticate_raw_key(
            pool,
            &tkey_plain,
            &headers,
            "/api/v1/teacher/exams",
            "teacher:exam:read",
        )
        .await;
        assert_eq!(old_res.unwrap_err().0, StatusCode::UNAUTHORIZED);
        assert!(authenticate_raw_key(
            pool,
            &new_plain,
            &headers,
            "/api/v1/teacher/exams",
            "teacher:exam:read"
        )
        .await
        .is_ok());

        // SEC-02: revoke -> 401
        revoke_api_key(pool, tkey_meta.id).await.unwrap();
        let rev_res = authenticate_raw_key(
            pool,
            &new_plain,
            &headers,
            "/api/v1/teacher/exams",
            "teacher:exam:read",
        )
        .await;
        assert_eq!(rev_res.unwrap_err().0, StatusCode::UNAUTHORIZED);

        // Cleanup test row
        let _ = sqlx::query("DELETE FROM api_keys WHERE id = $1")
            .bind(tkey_meta.id)
            .execute(pool)
            .await;
    }
}
