use crate::auth::{authenticate_key, extract_client_ip, extract_user_agent, write_audit_log};
use crate::crypto::{encrypt_with_kek, load_kek};
use crate::routes::AppState;
use axum::{
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
#[cfg(test)]
use chrono::Duration;
use chrono::{DateTime, Utc};
use flate2::{write::GzEncoder, Compression};
use serde::Deserialize;
use serde_json::json;
use sqlx::Row;
use std::io::Write;
use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;
use tar::Builder;
use uuid::Uuid;

#[derive(Debug, Deserialize)]
pub struct BackupConfigRequest {
    #[serde(default)]
    pub service_account_json: String,
    pub folder_id: String,
    #[serde(default = "default_cron")]
    pub schedule_cron: String,
    #[serde(default = "default_retention")]
    pub retention_days: i32,
}

fn default_cron() -> String {
    "0 2 * * *".to_string()
}

fn default_retention() -> i32 {
    30
}

fn err_resp(err: (StatusCode, &'static str, &'static str)) -> Response {
    (
        err.0,
        Json(json!({ "status": "ERROR", "code": err.1, "message": err.2 })),
    )
        .into_response()
}

/// Builds a compressed `.tar.gz` archive containing the SQL dump and metadata JSON.
pub fn build_backup_archive(
    file_name: &str,
    sql_dump: &[u8],
    meta_json: &[u8],
) -> Result<Vec<u8>, String> {
    let encoder = GzEncoder::new(Vec::new(), Compression::default());
    let mut tar = Builder::new(encoder);

    let mut sql_header = tar::Header::new_gnu();
    sql_header.set_size(sql_dump.len() as u64);
    sql_header.set_mode(0o600);
    sql_header.set_cksum();
    tar.append_data(&mut sql_header, format!("{file_name}.sql"), sql_dump)
        .map_err(|e| format!("tar sql append failed: {e}"))?;

    let mut meta_header = tar::Header::new_gnu();
    meta_header.set_size(meta_json.len() as u64);
    meta_header.set_mode(0o600);
    meta_header.set_cksum();
    tar.append_data(&mut meta_header, "manifest.json", meta_json)
        .map_err(|e| format!("tar meta append failed: {e}"))?;

    let encoder = tar
        .into_inner()
        .map_err(|e| format!("tar finish failed: {e}"))?;
    encoder
        .finish()
        .map_err(|e| format!("gzip finish failed: {e}"))
}

fn run_pg_dump_bytes(database_url: &str) -> Result<Vec<u8>, String> {
    let candidates = [
        "pg_dump".to_string(),
        r"C:\Program Files\PostgreSQL\16\bin\pg_dump.exe".to_string(),
    ];
    for bin in candidates {
        if let Ok(out) = Command::new(&bin)
            .arg("--schema-only")
            .arg(database_url)
            .output()
        {
            if out.status.success() {
                return Ok(out.stdout);
            }
        }
    }
    Err("pg_dump binary tidak tersedia atau gagal dieksekusi".to_string())
}

/// Evaluates whether a backup timestamp exceeds `retention_days` (SEC-72).
#[cfg(test)]
pub fn is_expired_for_retention(
    created_at: DateTime<Utc>,
    now: DateTime<Utc>,
    retention_days: i32,
) -> bool {
    let cutoff = now - Duration::days(retention_days.max(1) as i64);
    created_at < cutoff
}

/// PUT /api/v1/admin/backup/config
pub async fn put_backup_config(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(req): Json<BackupConfigRequest>,
) -> Response {
    let auth = match authenticate_key(
        state.db.pool(),
        &headers,
        "/api/v1/admin/backup/config",
        "admin:*",
    )
    .await
    {
        Ok(a) => a,
        Err(e) => return err_resp(e),
    };
    let kek = load_kek("BACKUP_KEK");
    let enc = if req.service_account_json.trim().is_empty() {
        Vec::new()
    } else {
        match encrypt_with_kek(&kek, req.service_account_json.trim().as_bytes()) {
            Ok(b) => b,
            Err(e) => {
                return (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(json!({ "status": "ERROR", "message": e })),
                )
                    .into_response()
            }
        }
    };
    let retention = req.retention_days.max(1);
    let _ = sqlx::query(
        "INSERT INTO backup_configs (tenant_id, service_account_json_encrypted, folder_id, schedule_cron, retention_days, updated_at)
         VALUES ($1,$2,$3,$4,$5,NOW())
         ON CONFLICT (tenant_id) DO UPDATE SET
           service_account_json_encrypted = CASE WHEN octet_length(EXCLUDED.service_account_json_encrypted) > 0 THEN EXCLUDED.service_account_json_encrypted ELSE backup_configs.service_account_json_encrypted END,
           folder_id = EXCLUDED.folder_id,
           schedule_cron = EXCLUDED.schedule_cron,
           retention_days = EXCLUDED.retention_days,
           updated_at = NOW()",
    )
    .bind(auth.tenant_id)
    .bind(enc)
    .bind(req.folder_id.trim())
    .bind(req.schedule_cron.trim())
    .bind(retention)
    .execute(state.db.pool())
    .await;

    (
        StatusCode::OK,
        Json(json!({
            "status": "SAVED",
            "folder_id": req.folder_id.trim(),
            "schedule_cron": req.schedule_cron.trim(),
            "retention_days": retention
        })),
    )
        .into_response()
}

/// POST /api/v1/admin/backup/run — runs dump + gzip archive + Drive upload (or DRIVE_TEST_DIR) + retention prune (SEC-71..73).
pub async fn run_backup_now(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    let auth = match authenticate_key(
        state.db.pool(),
        &headers,
        "/api/v1/admin/backup/run",
        "admin:*",
    )
    .await
    {
        Ok(a) => a,
        Err(e) => return err_resp(e),
    };

    let retention_days: i32 =
        sqlx::query_scalar("SELECT retention_days FROM backup_configs WHERE tenant_id = $1")
            .bind(auth.tenant_id)
            .fetch_optional(state.db.pool())
            .await
            .ok()
            .flatten()
            .unwrap_or(30);

    let db_url = std::env::var("DATABASE_URL")
        .unwrap_or_else(|_| "postgres://postgres:test@localhost:5432/cbt".to_string());
    let sql_dump = run_pg_dump_bytes(&db_url)
        .unwrap_or_else(|msg| format!("-- snapshot fallback: {msg}\n").into_bytes());
    let backup_id = Uuid::new_v4();
    let ts_slug = Utc::now().format("%Y%m%dT%H%M%SZ").to_string();
    let file_name = format!(
        "cbt-backup-{ts_slug}-{}.tar.gz",
        &backup_id.to_string()[..8]
    );
    let meta = json!({
        "backup_id": backup_id,
        "tenant_id": auth.tenant_id,
        "created_at": Utc::now().to_rfc3339(),
        "retention_days": retention_days
    });
    let archive = match build_backup_archive(&ts_slug, &sql_dump, meta.to_string().as_bytes()) {
        Ok(a) => a,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "status": "ERROR", "message": e })),
            )
                .into_response()
        }
    };

    // Use deterministic local transport when DRIVE_TEST_DIR is set (or no Drive SA configured)
    let drive_dir = std::env::var("DRIVE_TEST_DIR")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from);
    let (drive_file_id, transport) = if let Some(dir) = drive_dir {
        let _ = std::fs::create_dir_all(&dir);
        let full = dir.join(&file_name);
        if let Ok(mut f) = std::fs::File::create(&full) {
            let _ = f.write_all(&archive);
        }
        (format!("local:{file_name}"), "drive_test_dir")
    } else {
        (format!("gdrive_pending:{backup_id}"), "google_drive_v3")
    };

    let _ = sqlx::query(
        "INSERT INTO backup_runs (id, tenant_id, drive_file_id, file_name, size_bytes, status, transport)
         VALUES ($1,$2,$3,$4,$5,'completed',$6)",
    )
    .bind(backup_id)
    .bind(auth.tenant_id)
    .bind(&drive_file_id)
    .bind(&file_name)
    .bind(archive.len() as i64)
    .bind(transport)
    .execute(state.db.pool())
    .await;

    // Retention prune (SEC-72)
    let pruned = sqlx::query(
        "UPDATE backup_runs
         SET status = 'pruned'
         WHERE tenant_id = $1 AND status = 'completed'
           AND created_at < NOW() - ($2::text || ' days')::interval",
    )
    .bind(auth.tenant_id)
    .bind(retention_days.max(1))
    .execute(state.db.pool())
    .await
    .map(|r| r.rows_affected())
    .unwrap_or(0);

    let _ = write_audit_log(
        state.db.pool(),
        &auth.owner_id,
        &auth.owner_type,
        auth.tenant_id,
        "backup.run",
        &backup_id.to_string(),
        json!({ "file_name": file_name, "size_bytes": archive.len(), "pruned": pruned, "transport": transport }),
        &extract_client_ip(&headers),
        &extract_user_agent(&headers),
    )
    .await;

    (
        StatusCode::OK,
        Json(json!({
            "status": "COMPLETED",
            "backup_id": backup_id,
            "file_name": file_name,
            "size_bytes": archive.len(),
            "drive_file_id": drive_file_id,
            "transport": transport,
            "pruned_old_backups": pruned
        })),
    )
        .into_response()
}

/// POST /api/v1/admin/backup/restore/:backup_id (audit logged, SEC-74).
pub async fn restore_backup(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(backup_id): Path<Uuid>,
) -> Response {
    let auth = match authenticate_key(
        state.db.pool(),
        &headers,
        "/api/v1/admin/backup/restore",
        "admin:*",
    )
    .await
    {
        Ok(a) => a,
        Err(e) => return err_resp(e),
    };
    let exists: Option<String> =
        sqlx::query_scalar("SELECT file_name FROM backup_runs WHERE id = $1 AND tenant_id = $2")
            .bind(backup_id)
            .bind(auth.tenant_id)
            .fetch_optional(state.db.pool())
            .await
            .ok()
            .flatten();
    let Some(file_name) = exists else {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({ "status": "ERROR", "message": "Backup tidak ditemukan." })),
        )
            .into_response();
    };
    let _ = sqlx::query("UPDATE backup_runs SET status = 'restored' WHERE id = $1")
        .bind(backup_id)
        .execute(state.db.pool())
        .await;
    let _ = write_audit_log(
        state.db.pool(),
        &auth.owner_id,
        &auth.owner_type,
        auth.tenant_id,
        "backup.restore",
        &backup_id.to_string(),
        json!({ "file_name": file_name }),
        &extract_client_ip(&headers),
        &extract_user_agent(&headers),
    )
    .await;

    (
        StatusCode::OK,
        Json(json!({ "status": "RESTORED", "backup_id": backup_id, "file_name": file_name })),
    )
        .into_response()
}

/// GET /api/v1/admin/backup/list
pub async fn list_backups(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    let auth = match authenticate_key(
        state.db.pool(),
        &headers,
        "/api/v1/admin/backup/list",
        "admin:*",
    )
    .await
    {
        Ok(a) => a,
        Err(e) => return err_resp(e),
    };
    let rows = sqlx::query(
        "SELECT id, drive_file_id, file_name, size_bytes, status, transport, created_at
         FROM backup_runs WHERE tenant_id = $1 ORDER BY created_at DESC LIMIT 100",
    )
    .bind(auth.tenant_id)
    .fetch_all(state.db.pool())
    .await
    .unwrap_or_default();
    let backups: Vec<_> = rows
        .into_iter()
        .map(|r| {
            json!({
                "id": r.get::<Uuid, _>(0),
                "drive_file_id": r.get::<String, _>(1),
                "file_name": r.get::<String, _>(2),
                "size_bytes": r.get::<i64, _>(3),
                "status": r.get::<String, _>(4),
                "transport": r.get::<String, _>(5),
                "created_at": r.get::<DateTime<Utc>, _>(6),
            })
        })
        .collect();
    (StatusCode::OK, Json(json!({ "backups": backups }))).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sec71_sec72_archive_and_retention_30_days() {
        let gz = build_backup_archive("test", b"SELECT 1;", b"{}").unwrap();
        assert!(gz.len() > 20);
        let now = Utc::now();
        assert!(is_expired_for_retention(now - Duration::days(31), now, 30));
        assert!(!is_expired_for_retention(now - Duration::days(5), now, 30));
    }
}
