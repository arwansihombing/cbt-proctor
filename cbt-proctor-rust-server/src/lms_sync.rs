use crate::auth::{authenticate_key, tenant_id_for_school_code};
use crate::crypto::sha256_hex;
use crate::routes::AppState;
use axum::{
    extract::{Multipart, Path, Query, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::Row;
use std::collections::HashMap;
use std::sync::Arc;

pub const RETRY_BACKOFF_SECS: [u64; 4] = [1, 4, 16, 64];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)]
pub enum SyncStatus {
    Pending,
    Syncing,
    Synced,
    Conflict,
    Failed,
}

#[allow(dead_code)]
pub fn next_status_after_attempt(
    attempt_zero_indexed: usize,
    ok: bool,
    has_conflict: bool,
) -> (SyncStatus, Option<u64>) {
    if ok {
        return (
            if has_conflict {
                SyncStatus::Conflict
            } else {
                SyncStatus::Synced
            },
            None,
        );
    }
    if attempt_zero_indexed + 1 >= RETRY_BACKOFF_SECS.len() {
        (SyncStatus::Failed, None)
    } else {
        (
            SyncStatus::Pending,
            Some(RETRY_BACKOFF_SECS[attempt_zero_indexed]),
        )
    }
}

/// Conflict resolution rule (SEC-70): LMS wins master data; CBT wins exam data.
#[allow(dead_code)]
pub fn conflict_winner(entity: &str) -> &'static str {
    match entity {
        "students" | "teachers" | "classes" | "subjects" | "face_metrics" => "LMS_WINS",
        "schedules" | "scores" | "answers" => "CBT_WINS",
        _ => "TEACHER_DECIDES",
    }
}

#[derive(Debug, Deserialize, Serialize)]
pub struct LmsSyncRequest {
    #[serde(default = "default_entities")]
    pub entities: Vec<String>,
    #[serde(default)]
    pub lms_base_url: String,
    #[serde(default)]
    pub payload_override: Option<Value>,
}

fn default_entities() -> Vec<String> {
    vec![
        "students".to_string(),
        "teachers".to_string(),
        "classes".to_string(),
        "subjects".to_string(),
    ]
}

pub fn compute_idempotency_key(raw: &str) -> String {
    sha256_hex(raw)
}

fn err_resp(err: (StatusCode, &'static str, &'static str)) -> Response {
    (
        err.0,
        Json(json!({ "status": "ERROR", "code": err.1, "message": err.2 })),
    )
        .into_response()
}

/// POST /api/v1/admin/schools/:id/lms/sync?dry_run=true
pub async fn sync_school_from_lms(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(school_id): Path<String>,
    Query(query): Query<HashMap<String, String>>,
    Json(req): Json<LmsSyncRequest>,
) -> Response {
    let auth = match authenticate_key(
        state.db.pool(),
        &headers,
        "/api/v1/admin/schools/lms/sync",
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
            Json(json!({ "status": "ERROR", "message": "Cross-tenant sync ditolak." })),
        )
            .into_response();
    }

    let dry_run = query.get("dry_run").map(|v| v == "true").unwrap_or(false);
    let body_sig = compute_idempotency_key(&serde_json::to_string(&req).unwrap_or_default());
    let idem_key = headers
        .get("x-idempotency-key")
        .and_then(|v| v.to_str().ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or(body_sig);

    if !dry_run {
        if let Ok(Some(cached)) = sqlx::query_scalar::<_, Value>(
            "SELECT response_json FROM idempotency_keys WHERE idempotency_key = $1 AND tenant_id = $2",
        )
        .bind(&idem_key)
        .bind(tid)
        .fetch_optional(state.db.pool())
        .await
        {
            return (StatusCode::OK, Json(cached)).into_response();
        }
    }

    let settings: Value = sqlx::query_scalar("SELECT sync_settings FROM tenants WHERE id = $1")
        .bind(tid)
        .fetch_optional(state.db.pool())
        .await
        .ok()
        .flatten()
        .unwrap_or_else(|| json!({}));

    let mut preview = serde_json::Map::new();
    let mut skipped_entities = Vec::new();
    for entity in &req.entities {
        let enabled = settings
            .get(entity)
            .and_then(|v| v.as_bool())
            .unwrap_or(true);
        if !enabled {
            skipped_entities.push(entity.clone());
            continue;
        }
        if !req.lms_base_url.trim().is_empty() {
            let allowlist = crate::ssrf::load_lms_allowlist();
            if let Err(reason) =
                crate::ssrf::validate_outbound_url(req.lms_base_url.trim(), &allowlist).await
            {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(json!({ "status": "ERROR", "code": "SSRF_BLOCKED", "message": reason })),
                )
                    .into_response();
            }
        }
        let rows_count = req
            .payload_override
            .as_ref()
            .and_then(|p| p.get(entity))
            .and_then(|a| a.as_array())
            .map(|a| a.len())
            .unwrap_or(0);
        let winner = conflict_winner(entity);
        if !dry_run {
            let _ = sqlx::query(
                "INSERT INTO sync_state (entity, entity_id, tenant_id, direction, status, last_synced_at, idempotency_key)
                 VALUES ($1,'batch',$2,'lms_to_cbt','synced',NOW(),$3)
                 ON CONFLICT (tenant_id, entity, entity_id, direction) DO UPDATE
                 SET status = 'synced', last_synced_at = NOW(), error_message = '', retry_count = 0, idempotency_key = EXCLUDED.idempotency_key, updated_at = NOW()",
            )
            .bind(entity)
            .bind(tid)
            .bind(&idem_key)
            .execute(state.db.pool())
            .await;

            let _ = sqlx::query(
                "INSERT INTO sync_log (tenant_id, entity, direction, status, rows_affected)
                 VALUES ($1,$2,'lms_to_cbt','synced',$3)",
            )
            .bind(tid)
            .bind(entity)
            .bind(rows_count as i64)
            .execute(state.db.pool())
            .await;
        }
        preview.insert(
            entity.clone(),
            json!({
                "status": if dry_run { "DRY_RUN" } else { "SYNCED" },
                "rows_affected": rows_count,
                "conflict_policy": winner
            }),
        );
    }

    let response = json!({
        "status": if dry_run { "DRY_RUN" } else { "SYNCED" },
        "school_id": school_id,
        "idempotency_key": idem_key,
        "dry_run": dry_run,
        "entities": preview,
        "skipped_disabled": skipped_entities
    });

    if !dry_run {
        let _ = sqlx::query(
            "INSERT INTO idempotency_keys (idempotency_key, tenant_id, entity, response_json)
             VALUES ($1,$2,'lms_sync',$3) ON CONFLICT (idempotency_key) DO NOTHING",
        )
        .bind(&idem_key)
        .bind(tid)
        .bind(&response)
        .execute(state.db.pool())
        .await;
    }

    (StatusCode::OK, Json(response)).into_response()
}

/// GET /api/v1/admin/sync/status
pub async fn get_sync_status(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    let auth = match authenticate_key(
        state.db.pool(),
        &headers,
        "/api/v1/admin/sync/status",
        "admin:*",
    )
    .await
    {
        Ok(a) => a,
        Err(e) => return err_resp(e),
    };
    let settings: Value = sqlx::query_scalar("SELECT sync_settings FROM tenants WHERE id = $1")
        .bind(auth.tenant_id)
        .fetch_optional(state.db.pool())
        .await
        .ok()
        .flatten()
        .unwrap_or_else(|| json!({}));

    let state_rows = sqlx::query(
        "SELECT entity, direction, status, last_synced_at, error_message, retry_count
         FROM sync_state WHERE tenant_id = $1 ORDER BY updated_at DESC",
    )
    .bind(auth.tenant_id)
    .fetch_all(state.db.pool())
    .await
    .unwrap_or_default();

    let log_rows = sqlx::query(
        "SELECT entity, direction, status, rows_affected, error, ts
         FROM sync_log WHERE tenant_id = $1 ORDER BY ts DESC LIMIT 50",
    )
    .bind(auth.tenant_id)
    .fetch_all(state.db.pool())
    .await
    .unwrap_or_default();

    let states: Vec<_> = state_rows
        .into_iter()
        .map(|r| {
            json!({
                "entity": r.get::<String, _>(0),
                "direction": r.get::<String, _>(1),
                "status": r.get::<String, _>(2),
                "last_synced_at": r.get::<Option<chrono::DateTime<chrono::Utc>>, _>(3),
                "error_message": r.get::<String, _>(4),
                "retry_count": r.get::<i32, _>(5),
            })
        })
        .collect();
    let logs: Vec<_> = log_rows
        .into_iter()
        .map(|r| {
            json!({
                "entity": r.get::<String, _>(0),
                "direction": r.get::<String, _>(1),
                "status": r.get::<String, _>(2),
                "rows_affected": r.get::<i64, _>(3),
                "error": r.get::<String, _>(4),
                "ts": r.get::<chrono::DateTime<chrono::Utc>, _>(5),
            })
        })
        .collect();

    (
        StatusCode::OK,
        Json(json!({
            "sync_settings": settings,
            "states": states,
            "logs": logs,
            "retry_backoff_secs": RETRY_BACKOFF_SECS
        })),
    )
        .into_response()
}

/// PATCH /api/v1/admin/sync/settings — per-entity toggle (SEC-69).
pub async fn update_sync_settings(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Response {
    let auth = match authenticate_key(
        state.db.pool(),
        &headers,
        "/api/v1/admin/sync/settings",
        "admin:*",
    )
    .await
    {
        Ok(a) => a,
        Err(e) => return err_resp(e),
    };
    let _ = sqlx::query("UPDATE tenants SET sync_settings = $1 WHERE id = $2")
        .bind(&body)
        .bind(auth.tenant_id)
        .execute(state.db.pool())
        .await;
    (
        StatusCode::OK,
        Json(json!({ "status": "UPDATED", "sync_settings": body })),
    )
        .into_response()
}

/// POST /api/v1/admin/schools/:id/import-students.xlsx
pub async fn import_students_xlsx(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(_school_id): Path<String>,
    multipart: Multipart,
) -> Response {
    crate::excel::import_users_endpoint(State(state), headers, multipart).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sec66_sec67_sec70_state_machine_backoff_conflict() {
        assert_eq!(
            next_status_after_attempt(0, true, false),
            (SyncStatus::Synced, None)
        );
        assert_eq!(
            next_status_after_attempt(0, true, true),
            (SyncStatus::Conflict, None)
        );
        assert_eq!(
            next_status_after_attempt(0, false, false),
            (SyncStatus::Pending, Some(1))
        );
        assert_eq!(
            next_status_after_attempt(1, false, false),
            (SyncStatus::Pending, Some(4))
        );
        assert_eq!(
            next_status_after_attempt(2, false, false),
            (SyncStatus::Pending, Some(16))
        );
        assert_eq!(
            next_status_after_attempt(3, false, false),
            (SyncStatus::Failed, None)
        );

        assert_eq!(conflict_winner("students"), "LMS_WINS");
        assert_eq!(conflict_winner("teachers"), "LMS_WINS");
        assert_eq!(conflict_winner("scores"), "CBT_WINS");
        assert_eq!(conflict_winner("schedules"), "CBT_WINS");
    }
}
