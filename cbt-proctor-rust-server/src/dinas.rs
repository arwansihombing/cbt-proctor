use crate::auth::{authenticate_key, TENANT_DINAS_ID};
use crate::crypto::generate_random_hex;
use crate::db::now_ms;
use crate::models::ExamQuestion;
use crate::routes::AppState;
use axum::{
    extract::{Query, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use serde::Deserialize;
use serde_json::json;
use sqlx::Row;
use std::collections::HashMap;
use std::sync::Arc;
use uuid::Uuid;

#[derive(Debug, Deserialize)]
pub struct CreateDinasExamRequest {
    pub id: Option<String>,
    pub title: String,
    #[serde(default)]
    pub subject: String,
    #[serde(default = "default_dur")]
    pub duration_minutes: i64,
    #[serde(default)]
    pub target_schools: Vec<Uuid>,
    #[serde(default)]
    pub scheduled_start_iso: String,
    #[serde(default)]
    pub scheduled_end_iso: String,
    #[serde(default = "default_lang")]
    pub language: String,
    #[serde(default)]
    pub questions: Vec<ExamQuestion>,
}

fn default_dur() -> i64 {
    90
}

fn default_lang() -> String {
    "id".to_string()
}

fn err_resp(err: (StatusCode, &'static str, &'static str)) -> Response {
    (
        err.0,
        Json(json!({ "status": "ERROR", "code": err.1, "message": err.2 })),
    )
        .into_response()
}

/// GET /api/v1/dinas/exams — list all DINAS-scoped cross-school exams (SUPER_ADMIN / dinas:* only).
pub async fn list_dinas_exams(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    let auth =
        match authenticate_key(state.db.pool(), &headers, "/api/v1/dinas/exams", "dinas:*").await {
            Ok(a) => a,
            Err(e) => return err_resp(e),
        };
    if auth.owner_type != "dinas" {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({ "status": "ERROR", "code": "FORBIDDEN", "message": "Hanya SUPER_ADMIN Dinas." })),
        )
            .into_response();
    }

    let rows = sqlx::query(
        "SELECT id, title, subject, duration_minutes, target_schools, scheduled_start_iso, scheduled_end_iso, status, language, created_at_ms
         FROM exams WHERE scope = 'DINAS' ORDER BY created_at_ms DESC",
    )
    .fetch_all(state.db.pool())
    .await
    .unwrap_or_default();

    let exams: Vec<_> = rows
        .into_iter()
        .map(|r| {
            json!({
                "id": r.get::<String, _>(0),
                "title": r.get::<String, _>(1),
                "subject": r.get::<String, _>(2),
                "duration_minutes": r.get::<i64, _>(3),
                "scope": "DINAS",
                "target_schools": r.get::<Vec<Uuid>, _>(4),
                "scheduled_start_iso": r.get::<String, _>(5),
                "scheduled_end_iso": r.get::<String, _>(6),
                "status": r.get::<String, _>(7),
                "language": r.get::<String, _>(8),
                "created_at_ms": r.get::<i64, _>(9),
            })
        })
        .collect();

    (StatusCode::OK, Json(json!({ "exams": exams }))).into_response()
}

/// POST /api/v1/dinas/exams — only SUPER_ADMIN can create scope='DINAS' exams (SEC-49, SEC-50).
pub async fn create_dinas_exam(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(req): Json<CreateDinasExamRequest>,
) -> Response {
    let auth =
        match authenticate_key(state.db.pool(), &headers, "/api/v1/dinas/exams", "dinas:*").await {
            Ok(a) => a,
            Err(e) => return err_resp(e),
        };
    if auth.owner_type != "dinas" {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({ "status": "ERROR", "code": "DINAS_ONLY", "message": "SCHOOL_ADMIN tidak dapat membuat ujian scope DINAS." })),
        )
            .into_response();
    }
    if req.title.trim().is_empty() || req.target_schools.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "status": "ERROR", "message": "Judul dan minimal 1 target_schools wajib diisi." })),
        )
            .into_response();
    }
    let id = req
        .id
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| format!("DNS-2026-{}", generate_random_hex(3).to_ascii_uppercase()));
    let dinas_tid = Uuid::parse_str(TENANT_DINAS_ID).unwrap();
    let lang = if req.language.trim().eq_ignore_ascii_case("en") {
        "en"
    } else {
        "id"
    };
    let q_json = serde_json::to_string(&req.questions).unwrap_or_else(|_| "[]".to_string());
    let now = now_ms();

    let res = sqlx::query(
        "INSERT INTO exams (id, school_id, tenant_id, title, subject, duration_minutes, is_active, scope, target_schools, status, language, scheduled_start_iso, scheduled_end_iso, questions_json, created_at_ms)
         VALUES ($1,'DINAS-PROV',$2,$3,$4,$5,TRUE,'DINAS',$6,'published',$7,$8,$9,$10,$11)",
    )
    .bind(&id)
    .bind(dinas_tid)
    .bind(req.title.trim())
    .bind(req.subject.trim())
    .bind(req.duration_minutes.max(5))
    .bind(&req.target_schools)
    .bind(lang)
    .bind(req.scheduled_start_iso.trim())
    .bind(req.scheduled_end_iso.trim())
    .bind(q_json)
    .bind(now)
    .execute(state.db.pool())
    .await;

    match res {
        Ok(_) => (
            StatusCode::OK,
            Json(json!({
                "id": id,
                "scope": "DINAS",
                "status": "published",
                "language": lang,
                "target_schools": req.target_schools,
                "scheduled_start_iso": req.scheduled_start_iso,
                "scheduled_end_iso": req.scheduled_end_iso,
            })),
        )
            .into_response(),
        Err(e) => (
            StatusCode::BAD_REQUEST,
            Json(json!({ "status": "ERROR", "message": e.to_string() })),
        )
            .into_response(),
    }
}

/// GET /api/v1/dinas/analytics?exam_id=...&school_ids=...&group_by=school (uses cbt_admin BYPASSRLS).
pub async fn get_dinas_analytics(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let auth = match authenticate_key(
        state.db.pool(),
        &headers,
        "/api/v1/dinas/analytics",
        "dinas:*",
    )
    .await
    {
        Ok(a) => a,
        Err(e) => return err_resp(e),
    };
    if auth.owner_type != "dinas" {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({ "status": "ERROR", "message": "Hanya SUPER_ADMIN Dinas." })),
        )
            .into_response();
    }

    let base_url = std::env::var("DATABASE_URL")
        .unwrap_or_else(|_| "postgres://postgres:test@localhost:5432/cbt".to_string());
    let admin_pool = match crate::rls::connect_admin_pool(&base_url).await {
        Ok(p) => p,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "status": "ERROR", "message": e })),
            )
                .into_response()
        }
    };

    let exam_filter = query.get("exam_id").map(|s| s.trim()).unwrap_or("");
    let rows = if exam_filter.is_empty() {
        sqlx::query(
            "SELECT t.id, t.code, t.name,
                    COUNT(DISTINCT s.session_token) AS sessions,
                    COALESCE(AVG(s.score), 0)::float8 AS avg_score,
                    COUNT(DISTINCT a.id) AS alerts
             FROM tenants t
             LEFT JOIN sessions s ON s.tenant_id = t.id
             LEFT JOIN alerts a ON a.tenant_id = t.id
             WHERE t.type = 'school'
             GROUP BY t.id, t.code, t.name
             ORDER BY t.code ASC",
        )
        .fetch_all(&admin_pool)
        .await
    } else {
        sqlx::query(
            "SELECT t.id, t.code, t.name,
                    COUNT(DISTINCT s.session_token) AS sessions,
                    COALESCE(AVG(s.score), 0)::float8 AS avg_score,
                    COUNT(DISTINCT a.id) AS alerts
             FROM tenants t
             LEFT JOIN sessions s ON s.tenant_id = t.id AND s.exam_id = $1
             LEFT JOIN alerts a ON a.tenant_id = t.id
             WHERE t.type = 'school'
             GROUP BY t.id, t.code, t.name
             ORDER BY t.code ASC",
        )
        .bind(exam_filter)
        .fetch_all(&admin_pool)
        .await
    };

    let mut total_sessions = 0i64;
    let mut total_alerts = 0i64;
    let per_school: Vec<_> = rows
        .unwrap_or_default()
        .into_iter()
        .map(|r| {
            let sess: i64 = r.get(3);
            let al: i64 = r.get(5);
            total_sessions += sess;
            total_alerts += al;
            json!({
                "tenant_id": r.get::<Uuid, _>(0),
                "school_code": r.get::<String, _>(1),
                "school_name": r.get::<String, _>(2),
                "sessions": sess,
                "avg_score": r.get::<f64, _>(4),
                "alerts": al,
            })
        })
        .collect();

    (
        StatusCode::OK,
        Json(json!({
            "scope": "DINAS",
            "exam_id": exam_filter,
            "aggregate": {
                "total_schools": per_school.len(),
                "total_sessions": total_sessions,
                "total_alerts": total_alerts
            },
            "per_school": per_school
        })),
    )
        .into_response()
}
