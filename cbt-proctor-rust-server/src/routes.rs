use crate::ai::{generate_questions_with_gemini, grade_essay, run_educational_ocr};
use crate::auth::{
    authenticate_key, create_api_key, extract_client_ip, extract_user_agent, list_api_keys,
    revoke_api_key, rotate_api_key, school_code_for_tenant_id, write_audit_log,
    CreateApiKeyRequest,
};
use crate::crypto::{
    constant_time_eq, derive_session_dek, encrypt_chunk_v2, encrypt_exam_package, generate_dek,
    generate_random_hex, load_kek, sha256_hex, unwrap_dek, wrap_dek,
};
use crate::db::{now_ms, ServerDb};
use crate::face::{cosine_similarity, process_face_image};
use crate::models::{
    ChunkQuery, CreateExamRequest, CreateSchoolRequest, ExamManifest, ExamQuestion,
    ExamQuestionSanitized, ExamRecord, FaceTestRequest, GeminiSettingsRequest,
    GenerateQuestionsRequest, GradeEssayRequest, OcrRequest, PublicSubmitRequest, QuestionStub,
    SupervisorUnlockRequest, SyncAlertsRequest, SyncAnswersRequest, TeacherPullLmsRequest,
    UpdateSchoolLmsRequest, UpdateSchoolRequest, UpsertUserRequest, VerifyFaceRequest,
};
use axum::{
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    response::{
        sse::{Event, KeepAlive, Sse},
        Html, IntoResponse, Response,
    },
    Json,
};
use base64::{engine::general_purpose::STANDARD as BASE64, Engine};
use serde_json::{json, Value};
use sqlx::Row;
use std::convert::Infallible;
use std::sync::Arc;
use tokio::sync::broadcast;
use tokio_stream::{wrappers::BroadcastStream, StreamExt};

pub struct AppState {
    pub db: ServerDb,
    pub tx: broadcast::Sender<String>,
    pub env_gemini_api_key: Option<String>,
}

const INDEX_HTML: &str = include_str!("../static/index.html");
const STYLES_CSS: &str = include_str!("../static/styles.css");
const APP_JS: &str = include_str!("../static/app.js");

fn api_err(status: StatusCode, msg: impl Into<String>) -> Response {
    (
        status,
        Json(json!({ "status": "ERROR", "message": msg.into() })),
    )
        .into_response()
}

fn broadcast_event(state: &AppState, kind: &str, data: Value) {
    let payload = json!({ "kind": kind, "data": data, "ts": now_ms() }).to_string();
    let _ = state.tx.send(payload);
}

fn extract_bearer(headers: &HeaderMap) -> Option<String> {
    let raw = headers.get("authorization")?.to_str().ok()?;
    raw.strip_prefix("Bearer ")
        .or_else(|| raw.strip_prefix("bearer "))
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

async fn active_gemini_key(state: &AppState) -> Option<String> {
    if let Ok(Some(saved)) = state.db.get_setting("gemini_api_key").await {
        if !saved.trim().is_empty() {
            return Some(saved.trim().to_string());
        }
    }
    state
        .env_gemini_api_key
        .as_ref()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

fn sanitize_questions_slice(
    exam: &ExamRecord,
    start_1_indexed: usize,
    limit: usize,
) -> (usize, usize, usize, Vec<ExamQuestionSanitized>) {
    let total = exam.questions.len();
    let chunk_size = limit.clamp(1, 20);
    let safe_start = start_1_indexed.clamp(1, total.max(1));
    let aligned_zero = ((safe_start - 1) / chunk_size) * chunk_size;
    let end_zero = (aligned_zero + chunk_size).min(total);
    let chunk_index = aligned_zero / chunk_size;

    let slice = if total == 0 {
        vec![]
    } else {
        exam.questions[aligned_zero..end_zero]
            .iter()
            .enumerate()
            .map(|(offset, q)| ExamQuestionSanitized {
                id: q.id.clone(),
                number: aligned_zero + offset + 1,
                prompt: q.prompt.clone(),
                prompt_html: q.prompt_html.clone(),
                image_b64: q.image_b64.clone(),
                math_latex: q.math_latex.clone(),
                question_type: q.question_type.clone(),
                options: q.options.clone(),
                allow_photo_answer: q.allow_photo_answer || q.question_type == "essay",
                technical_terms: q.technical_terms.clone(),
            })
            .collect()
    };

    (chunk_index, aligned_zero + 1, end_zero, slice)
}

fn build_manifest(exam: &ExamRecord) -> ExamManifest {
    ExamManifest {
        exam_id: exam.id.clone(),
        title: exam.title.clone(),
        subject: exam.subject.clone(),
        duration_minutes: exam.duration_minutes,
        total_questions: exam.questions.len(),
        chunk_size: 5,
        question_stubs: exam
            .questions
            .iter()
            .enumerate()
            .map(|(i, q)| QuestionStub {
                number: i + 1,
                id: q.id.clone(),
                question_type: q.question_type.clone(),
            })
            .collect(),
    }
}

// ---------- Static RWD Frontend ----------

pub async fn serve_index(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Html<String> {
    let host = headers
        .get("host")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .split(':')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    let row = sqlx::query(
        "SELECT code, COALESCE(branding->>'primary_color', '#2563EB')
         FROM tenants
         WHERE LOWER(domain_custom) = $1 OR LOWER(domain_system) = $1
         LIMIT 1",
    )
    .bind(&host)
    .fetch_optional(state.db.pool())
    .await
    .ok()
    .flatten();
    let (code, color) = row
        .map(|r| (r.get::<String, _>(0), r.get::<String, _>(1)))
        .unwrap_or_else(|| ("SCH-SMAN1".to_string(), "#2563EB".to_string()));
    Html(crate::branding::inject_tenant_branding(
        INDEX_HTML, &code, &color,
    ))
}

pub async fn serve_styles() -> Response {
    (
        StatusCode::OK,
        [("content-type", "text/css; charset=utf-8")],
        STYLES_CSS,
    )
        .into_response()
}

pub async fn serve_js() -> Response {
    (
        StatusCode::OK,
        [("content-type", "application/javascript; charset=utf-8")],
        APP_JS,
    )
        .into_response()
}

pub async fn health_check(State(state): State<Arc<AppState>>) -> Response {
    let gemini_enabled = active_gemini_key(&state).await.is_some();
    (
        StatusCode::OK,
        Json(json!({
            "status": "OK",
            "service": "cbt-proctor-rust-server",
            "gemini_enabled": gemini_enabled,
            "timestamp_ms": now_ms()
        })),
    )
        .into_response()
}

// ---------- APK Proktor Contract Endpoints ----------

pub async fn verify_face(
    State(state): State<Arc<AppState>>,
    Json(req): Json<VerifyFaceRequest>,
) -> Response {
    let mode = req.mode.trim().to_ascii_uppercase();

    let school = if mode == "API_KEY" {
        match state.db.find_school_by_api_key(&req.api_key).await {
            Ok(Some(s)) => s,
            Ok(None) => return api_err(StatusCode::UNAUTHORIZED, "API Key sekolah tidak valid."),
            Err(e) => return api_err(StatusCode::INTERNAL_SERVER_ERROR, e),
        }
    } else {
        let schools = match state.db.list_schools().await {
            Ok(list) => list,
            Err(e) => return api_err(StatusCode::INTERNAL_SERVER_ERROR, e),
        };
        schools
            .iter()
            .find(|s| !s.domain.is_empty() && req.exam_url.contains(&s.domain))
            .cloned()
            .or_else(|| schools.into_iter().next())
            .unwrap()
    };

    let user_opt = match state
        .db
        .find_user_by_code(&school.id, &req.student_id)
        .await
    {
        Ok(u) => u,
        Err(e) => return api_err(StatusCode::INTERNAL_SERVER_ERROR, e),
    };

    let mut similarity: Option<f32> = None;
    let mut local_face_key: Option<Vec<f32>> = None;
    let mut student_name = format!("Peserta {}", req.student_id.trim());

    if let Some(enrolled) = user_opt {
        if enrolled.user.status != "ACTIVE" {
            return api_err(StatusCode::FORBIDDEN, "Akun peserta sedang dinonaktifkan.");
        }
        student_name = enrolled.user.full_name.clone();

        if let Some(master_emb) = enrolled.face_embedding {
            if let Some(first_frame) = req.frames_jpeg_base64.first() {
                if let Ok(proc_frame) = process_face_image(first_frame) {
                    if let Ok(sim) = cosine_similarity(&master_emb, &proc_frame.embedding) {
                        similarity = Some(sim);
                        if school.strict_face_match && sim < 0.72 {
                            return (
                                StatusCode::UNAUTHORIZED,
                                Json(json!({
                                    "status": "REJECTED",
                                    "similarity": sim,
                                    "message": format!("Wajah tidak cocok dengan data master siswa (similarity {:.2}).", sim)
                                })),
                            )
                                .into_response();
                        }
                    }
                }
            }
            if school.local_face_key_mode == "SERVER_MASTER" {
                local_face_key = Some(master_emb);
            }
        }
    } else if school.strict_face_match {
        return api_err(
            StatusCode::UNAUTHORIZED,
            "NIS/ID siswa tidak terdaftar di database master sekolah ini.",
        );
    }

    let exam_id = state
        .db
        .find_active_exam_for_school(&school.id)
        .await
        .ok()
        .flatten()
        .map(|e| e.id);
    let session = match state
        .db
        .create_session(
            &school.id,
            req.student_id.trim(),
            &student_name,
            &mode,
            exam_id.as_deref(),
            &req.device_model,
            similarity,
        )
        .await
    {
        Ok(s) => s,
        Err(e) => return api_err(StatusCode::INTERNAL_SERVER_ERROR, e),
    };

    broadcast_event(&state, "session_started", json!(session));

    (
        StatusCode::OK,
        Json(json!({
            "status": "VERIFIED",
            "session_token": session.session_token,
            "student_name": student_name,
            "school_name": school.name,
            "supervisor_token_hash": school.supervisor_token_hash,
            "local_face_key": local_face_key,
            "similarity": similarity,
            "message": "Wajah terverifikasi. Selamat mengerjakan ujian."
        })),
    )
        .into_response()
}

pub async fn get_exam_manifest(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    let api_key = match headers
        .get("x-school-api-key")
        .and_then(|v| v.to_str().ok())
    {
        Some(k) if !k.trim().is_empty() => k.trim().to_string(),
        _ => {
            return api_err(
                StatusCode::UNAUTHORIZED,
                "Header X-School-Api-Key wajib dikirim.",
            )
        }
    };
    let token = match extract_bearer(&headers) {
        Some(t) => t,
        None => {
            return api_err(
                StatusCode::UNAUTHORIZED,
                "Bearer session_token wajib dikirim.",
            )
        }
    };
    let school = match state.db.find_school_by_api_key(&api_key).await {
        Ok(Some(s)) => s,
        _ => return api_err(StatusCode::UNAUTHORIZED, "API Key sekolah tidak valid."),
    };
    if state
        .db
        .find_session(&token)
        .await
        .ok()
        .flatten()
        .map(|s| s.school_id != school.id)
        .unwrap_or(true)
    {
        return api_err(StatusCode::UNAUTHORIZED, "Session token tidak valid.");
    }
    match state.db.find_active_exam_for_school(&school.id).await {
        Ok(Some(exam)) => (StatusCode::OK, Json(build_manifest(&exam))).into_response(),
        _ => api_err(
            StatusCode::NOT_FOUND,
            "Belum ada ujian aktif untuk sekolah ini.",
        ),
    }
}

#[derive(Debug, serde::Deserialize)]
pub struct StartSessionV2Request {
    pub exam_id: String,
    pub student_id: String,
    #[serde(default)]
    pub student_name: String,
    #[serde(default)]
    pub device_model: String,
}

async fn ensure_exam_dek(pool: &sqlx::PgPool, exam_id: &str) -> Result<[u8; 32], String> {
    let kek = load_kek("CHUNK_KEK");
    let existing: Option<Option<Vec<u8>>> =
        sqlx::query_scalar("SELECT dek_encrypted FROM exams WHERE id = $1")
            .bind(exam_id)
            .fetch_optional(pool)
            .await
            .map_err(|e| e.to_string())?;
    match existing {
        Some(Some(blob)) => unwrap_dek(&kek, &blob),
        Some(None) => {
            let dek = generate_dek();
            let wrapped = wrap_dek(&kek, &dek)?;
            sqlx::query(
                "UPDATE exams SET dek_encrypted = $1, dek_rotated_at = NOW() WHERE id = $2",
            )
            .bind(wrapped)
            .bind(exam_id)
            .execute(pool)
            .await
            .map_err(|e| e.to_string())?;
            Ok(dek)
        }
        None => Err("Ujian tidak ditemukan.".to_string()),
    }
}

/// Decision D2: POST /api/v1/exam/session/start
/// Returns session_id + session_dek_b64 (HKDF-SHA256 derived from exam_dek + session_id).
pub async fn start_exam_session_v2(
    State(state): State<Arc<AppState>>,
    Json(req): Json<StartSessionV2Request>,
) -> Response {
    let exam = match state.db.find_exam_by_id(&req.exam_id).await {
        Ok(Some(e)) => e,
        Ok(None) => return api_err(StatusCode::NOT_FOUND, "Ujian tidak ditemukan."),
        Err(e) => return api_err(StatusCode::INTERNAL_SERVER_ERROR, e),
    };
    let exam_dek = match ensure_exam_dek(state.db.pool(), &exam.id).await {
        Ok(d) => d,
        Err(e) => return api_err(StatusCode::INTERNAL_SERVER_ERROR, e),
    };
    let session_id = uuid::Uuid::new_v4();
    let session_token = format!("tok_{}", generate_random_hex(20));
    let sname = if req.student_name.trim().is_empty() {
        format!("Peserta {}", req.student_id.trim())
    } else {
        req.student_name.trim().to_string()
    };
    let now = now_ms();
    let (q_order, opt_order) = crate::pool::compute_session_scramble(
        &session_id.to_string(),
        req.student_id.trim(),
        &exam.id,
        &exam.questions,
    );
    if let Err(e) = sqlx::query(
        "INSERT INTO sessions (session_token, session_id, school_id, tenant_id, student_id, student_name, mode, exam_id, device_model, lock_status, violation_count, answered_count, question_order, option_order, last_seen_ms, created_at_ms)
         VALUES ($1,$2,$3,COALESCE((SELECT t.id FROM tenants t WHERE t.code = $3),'00000000-0000-4000-8000-000000000101'::uuid),$4,$5,'API_KEY',$6,$7,'ACTIVE',0,0,$8,$9,$10,$10)",
    )
    .bind(&session_token)
    .bind(session_id)
    .bind(&exam.school_id)
    .bind(req.student_id.trim())
    .bind(&sname)
    .bind(&exam.id)
    .bind(req.device_model.trim())
    .bind(serde_json::to_value(&q_order).unwrap_or_default())
    .bind(serde_json::to_value(&opt_order).unwrap_or_default())
    .bind(now)
    .execute(state.db.pool())
    .await
    {
        return api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string());
    }

    let meta_row = sqlx::query(
        "SELECT COALESCE(e.language, 'id'), COALESCE(e.scope, 'SCHOOL'), COALESCE(e.target_schools, '{}'::uuid[]),
                COALESCE(t.branding, '{}'::jsonb)
         FROM exams e
         LEFT JOIN tenants t ON t.code = e.school_id
         WHERE e.id = $1",
    )
    .bind(&exam.id)
    .fetch_optional(state.db.pool())
    .await
    .ok()
    .flatten();
    let (exam_language, exam_scope, target_schools, tenant_branding): (
        String,
        String,
        Vec<uuid::Uuid>,
        serde_json::Value,
    ) = meta_row
        .map(|r| (r.get(0), r.get(1), r.get(2), r.get(3)))
        .unwrap_or_else(|| ("id".to_string(), "SCHOOL".to_string(), vec![], json!({})));

    let session_dek = derive_session_dek(&exam_dek, &session_id.to_string());
    (
        StatusCode::OK,
        [("cache-control", "no-store")],
        Json(json!({
            "session_id": session_id,
            "session_token": session_token,
            "session_dek_b64": BASE64.encode(session_dek),
            "exam_meta": build_manifest(&exam),
            "question_order": q_order,
            "option_order": opt_order,
            "language": exam_language,
            "scope": exam_scope,
            "target_schools": target_schools,
            "branding": tenant_branding,
        })),
    )
        .into_response()
}

/// T2: Rotate per-exam DEK and invalidate all existing sessions for the exam.
pub async fn rotate_exam_dek_endpoint(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(exam_id): Path<String>,
) -> Response {
    let auth = match authenticate_key(
        state.db.pool(),
        &headers,
        "/api/v1/admin/exams/rotate-dek",
        "admin:*",
    )
    .await
    {
        Ok(a) => a,
        Err(e) => return auth_err(e),
    };
    let kek = load_kek("CHUNK_KEK");
    let new_dek = generate_dek();
    let wrapped = match wrap_dek(&kek, &new_dek) {
        Ok(w) => w,
        Err(e) => return api_err(StatusCode::INTERNAL_SERVER_ERROR, e),
    };
    let updated =
        sqlx::query("UPDATE exams SET dek_encrypted = $1, dek_rotated_at = NOW() WHERE id = $2")
            .bind(wrapped)
            .bind(&exam_id)
            .execute(state.db.pool())
            .await;
    match updated {
        Ok(res) if res.rows_affected() > 0 => {
            let invalidated = sqlx::query(
                "UPDATE sessions SET invalidated_at = NOW() WHERE exam_id = $1 AND invalidated_at IS NULL",
            )
            .bind(&exam_id)
            .execute(state.db.pool())
            .await
            .map(|r| r.rows_affected())
            .unwrap_or(0);
            let _ = write_audit_log(
                state.db.pool(),
                &auth.owner_id,
                &auth.owner_type,
                auth.tenant_id,
                "exam.rotate_dek",
                &exam_id,
                json!({ "invalidated_sessions": invalidated }),
                &extract_client_ip(&headers),
                &extract_user_agent(&headers),
            )
            .await;
            (
                StatusCode::OK,
                Json(json!({
                    "status": "ROTATED",
                    "exam_id": exam_id,
                    "invalidated_sessions": invalidated,
                    "invalidate_client_cache": true
                })),
            )
                .into_response()
        }
        Ok(_) => api_err(StatusCode::NOT_FOUND, "Ujian tidak ditemukan."),
        Err(e) => api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

pub async fn get_encrypted_exam_chunk(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(query_map): Query<std::collections::HashMap<String, String>>,
) -> Response {
    // T2 / D2 flow: X-Session-Token -> HKDF session_dek + AAD ({exam_id}:{chunk_index}:{session_id})
    if let Some(sess_tok) = headers
        .get("x-session-token")
        .and_then(|v| v.to_str().ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
    {
        let row = sqlx::query(
            "SELECT session_id, exam_id, student_id, invalidated_at FROM sessions WHERE session_token = $1 OR session_id::text = $1",
        )
        .bind(&sess_tok)
        .fetch_optional(state.db.pool())
        .await;
        let Some(r) = row.ok().flatten() else {
            return api_err(StatusCode::UNAUTHORIZED, "X-Session-Token tidak valid.");
        };
        let session_id: uuid::Uuid = r.get(0);
        let session_exam_id: Option<String> = r.get(1);
        let student_id: String = r.get(2);
        let invalidated_at: Option<chrono::DateTime<chrono::Utc>> = r.get(3);
        if invalidated_at.is_some() {
            return (
                StatusCode::UNAUTHORIZED,
                Json(json!({ "status": "ERROR", "code": "SESSION_INVALIDATED", "invalidate_client_cache": true, "message": "DEK ujian dirotasi; mulai ulang sesi." })),
            )
                .into_response();
        }
        let Some(exam_id) = session_exam_id else {
            return api_err(StatusCode::BAD_REQUEST, "Sesi belum terikat ke ujian.");
        };
        // SEC-09: Reject cross-exam request (AAD mismatch)
        if let Some(req_exam) = query_map.get("exam_id").filter(|s| !s.trim().is_empty()) {
            if req_exam.trim() != exam_id {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(json!({ "status": "ERROR", "code": "AAD_MISMATCH", "message": "exam_id tidak cocok dengan sesi aktif." })),
                )
                    .into_response();
            }
        }
        let exam = match state.db.find_exam_by_id(&exam_id).await {
            Ok(Some(e)) => e,
            _ => return api_err(StatusCode::NOT_FOUND, "Ujian tidak ditemukan."),
        };
        let exam_dek = match ensure_exam_dek(state.db.pool(), &exam.id).await {
            Ok(d) => d,
            Err(e) => return api_err(StatusCode::INTERNAL_SERVER_ERROR, e),
        };
        let session_dek = derive_session_dek(&exam_dek, &session_id.to_string());
        let start = query_map
            .get("start")
            .and_then(|s| s.parse::<usize>().ok())
            .unwrap_or(1);
        let limit = query_map
            .get("limit")
            .and_then(|s| s.parse::<usize>().ok())
            .unwrap_or(5);
        let (chunk_index, start_num, end_num, slice) =
            sanitize_questions_slice(&exam, start, limit);
        let aad = format!("{}:{}:{}", exam.id, chunk_index, session_id);
        let payload_json = json!({
            "exam_id": exam.id,
            "chunk_index": chunk_index,
            "start": start_num,
            "end": end_num,
            "total_questions": exam.questions.len(),
            "questions": slice
        })
        .to_string();

        return match encrypt_chunk_v2(&session_dek, &payload_json, aad.as_bytes()) {
            Ok((ciphertext_b64, nonce_b64)) => {
                let _ = sqlx::query(
                    "INSERT INTO chunk_access_log (exam_id, tenant_id, chunk_index, session_id, student_id, ip)
                     VALUES ($1,COALESCE((SELECT e.tenant_id FROM exams e WHERE e.id = $1),'00000000-0000-4000-8000-000000000101'::uuid),$2,$3,$4,$5)",
                )
                .bind(&exam.id)
                .bind(chunk_index as i64)
                .bind(session_id)
                .bind(&student_id)
                .bind(extract_client_ip(&headers))
                .execute(state.db.pool())
                .await;
                (
                    StatusCode::OK,
                    [("cache-control", "no-store")],
                    Json(json!({
                        "exam_id": exam.id,
                        "chunk_index": chunk_index,
                        "start": start_num,
                        "end": end_num,
                        "total_questions": exam.questions.len(),
                        "nonce_b64": nonce_b64,
                        "ciphertext_b64": ciphertext_b64,
                        "aad_b64": BASE64.encode(aad.as_bytes())
                    })),
                )
                    .into_response()
            }
            Err(e) => api_err(StatusCode::INTERNAL_SERVER_ERROR, e),
        };
    }

    // Legacy v1.0 fallback (X-School-Api-Key + Bearer)
    let api_key = match headers
        .get("x-school-api-key")
        .and_then(|v| v.to_str().ok())
    {
        Some(k) if !k.trim().is_empty() => k.trim().to_string(),
        _ => {
            return api_err(
                StatusCode::UNAUTHORIZED,
                "Header X-Session-Token wajib dikirim.",
            )
        }
    };
    let token = match extract_bearer(&headers) {
        Some(t) => t,
        None => {
            return api_err(
                StatusCode::UNAUTHORIZED,
                "Bearer session_token wajib dikirim.",
            )
        }
    };
    let school = match state.db.find_school_by_api_key(&api_key).await {
        Ok(Some(s)) => s,
        _ => return api_err(StatusCode::UNAUTHORIZED, "API Key sekolah tidak valid."),
    };
    if state
        .db
        .find_session(&token)
        .await
        .ok()
        .flatten()
        .map(|s| s.school_id != school.id)
        .unwrap_or(true)
    {
        return api_err(StatusCode::UNAUTHORIZED, "Session token tidak valid.");
    }
    let exam = match state.db.find_active_exam_for_school(&school.id).await {
        Ok(Some(e)) => e,
        _ => return api_err(StatusCode::NOT_FOUND, "Belum ada ujian aktif."),
    };

    let start = query_map
        .get("start")
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(1);
    let limit = query_map
        .get("limit")
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(5);
    let (chunk_index, start_num, end_num, slice) = sanitize_questions_slice(&exam, start, limit);

    let payload_json = json!({
        "exam_id": exam.id,
        "chunk_index": chunk_index,
        "start": start_num,
        "end": end_num,
        "total_questions": exam.questions.len(),
        "questions": slice
    })
    .to_string();

    let salt = format!(
        "salt-{}-c{}-{}",
        school.id,
        chunk_index,
        generate_random_hex(4)
    );
    match encrypt_exam_package(&payload_json, &api_key, &salt) {
        Ok((ciphertext_b64, nonce_b64)) => (
            StatusCode::OK,
            Json(json!({
                "exam_id": exam.id,
                "chunk_index": chunk_index,
                "start": start_num,
                "end": end_num,
                "total_questions": exam.questions.len(),
                "ciphertext_b64": ciphertext_b64,
                "nonce_b64": nonce_b64,
                "salt": salt
            })),
        )
            .into_response(),
        Err(e) => api_err(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

pub async fn get_encrypted_exam_package(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Response {
    let api_key = match headers
        .get("x-school-api-key")
        .and_then(|v| v.to_str().ok())
    {
        Some(k) if !k.trim().is_empty() => k.trim().to_string(),
        _ => {
            return api_err(
                StatusCode::UNAUTHORIZED,
                "Header X-School-Api-Key wajib dikirim.",
            )
        }
    };
    let token = match extract_bearer(&headers) {
        Some(t) => t,
        None => {
            return api_err(
                StatusCode::UNAUTHORIZED,
                "Bearer session_token wajib dikirim.",
            )
        }
    };
    let school = match state.db.find_school_by_api_key(&api_key).await {
        Ok(Some(s)) => s,
        _ => return api_err(StatusCode::UNAUTHORIZED, "API Key sekolah tidak valid."),
    };
    if state
        .db
        .find_session(&token)
        .await
        .ok()
        .flatten()
        .map(|s| s.school_id != school.id)
        .unwrap_or(true)
    {
        return api_err(StatusCode::UNAUTHORIZED, "Session token tidak valid.");
    }
    let exam = match state.db.find_active_exam_for_school(&school.id).await {
        Ok(Some(e)) => e,
        _ => {
            return api_err(
                StatusCode::NOT_FOUND,
                "Belum ada ujian aktif untuk sekolah ini.",
            )
        }
    };

    let (_, _, _, questions) = sanitize_questions_slice(&exam, 1, exam.questions.len().max(1));
    let payload_json = json!({
        "exam_id": exam.id,
        "title": exam.title,
        "duration_minutes": exam.duration_minutes,
        "questions": questions
    })
    .to_string();

    let salt = format!("salt-{}-{}", school.id, generate_random_hex(4));
    match encrypt_exam_package(&payload_json, &api_key, &salt) {
        Ok((ciphertext_b64, nonce_b64)) => (
            StatusCode::OK,
            Json(json!({
                "exam_id": exam.id,
                "ciphertext_b64": ciphertext_b64,
                "nonce_b64": nonce_b64,
                "salt": salt
            })),
        )
            .into_response(),
        Err(e) => api_err(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

pub async fn sync_alerts(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(req): Json<SyncAlertsRequest>,
) -> Response {
    let token = match extract_bearer(&headers) {
        Some(t) => t,
        None => {
            return api_err(
                StatusCode::UNAUTHORIZED,
                "Bearer session_token wajib dikirim.",
            )
        }
    };
    let session = match state.db.find_session(&token).await {
        Ok(Some(s)) => s,
        _ => return api_err(StatusCode::UNAUTHORIZED, "Session token tidak valid."),
    };

    let mut accepted = Vec::new();
    let mut latest_status: Option<String> = None;
    let mut latest_vc: Option<u32> = None;

    for a in &req.alerts {
        let payload_str = a.payload.to_string();
        if state
            .db
            .insert_alert(
                &token,
                &session.school_id,
                &req.student_id,
                a.local_id,
                a.timestamp_ms,
                &a.event_type,
                &a.severity,
                &payload_str,
            )
            .await
            .is_ok()
        {
            accepted.push(a.local_id);
            if let Some(st) = a.payload.get("lock_status").and_then(|v| v.as_str()) {
                latest_status = Some(st.to_string());
            }
            if let Some(vc) = a.payload.get("violation_count").and_then(|v| v.as_u64()) {
                latest_vc = Some(vc as u32);
            }
            if a.event_type == "FACE_MISMATCH_IMPOSTOR" || latest_vc.unwrap_or(0) >= 3 {
                latest_status = Some("PERMANENT_LOCK".to_string());
            }
        }
    }
    if let Some(st) = latest_status {
        let _ = state.db.update_session_status(&token, &st, latest_vc).await;
    }

    broadcast_event(
        &state,
        "alerts_synced",
        json!({ "student_id": req.student_id, "count": accepted.len() }),
    );
    (
        StatusCode::OK,
        Json(json!({ "status": "OK", "accepted_local_ids": accepted })),
    )
        .into_response()
}

pub async fn sync_answers(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(req): Json<SyncAnswersRequest>,
) -> Response {
    let token = match extract_bearer(&headers) {
        Some(t) => t,
        None => {
            return api_err(
                StatusCode::UNAUTHORIZED,
                "Bearer session_token wajib dikirim.",
            )
        }
    };
    let session = match state.db.find_session(&token).await {
        Ok(Some(s)) => s,
        _ => return api_err(StatusCode::UNAUTHORIZED, "Session token tidak valid."),
    };
    let saved_count = req.answers.len();
    match state
        .db
        .save_answers_and_grade(
            &req.exam_id,
            &req.student_id,
            &session.student_name,
            &req.answers,
            Some(&token),
            "APK_NATIVE",
        )
        .await
    {
        Ok(sub) => {
            broadcast_event(&state, "answers_synced", json!(sub));
            (
                StatusCode::OK,
                Json(json!({ "status": "OK", "saved_count": saved_count, "score": sub.score })),
            )
                .into_response()
        }
        Err(e) => api_err(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

#[derive(Debug, serde::Deserialize)]
pub struct AdminUnlockRequest {
    pub reason: String,
}

/// T5: Admin/proctor-senior unlocks a PERMANENT_LOCK session while preserving violation_count.
pub async fn admin_unlock_session(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(session_ref): Path<String>,
    Json(req): Json<AdminUnlockRequest>,
) -> Response {
    let auth = match authenticate_key(
        state.db.pool(),
        &headers,
        "/api/v1/admin/proctor/unlock",
        "proctor:unlock:*",
    )
    .await
    {
        Ok(a) => a,
        Err(e) => return auth_err(e),
    };
    if !matches!(auth.owner_type.as_str(), "school" | "dinas" | "proctor") {
        return api_err(
            StatusCode::FORBIDDEN,
            "Hanya admin atau proktor senior yang dapat membuka PERMANENT_LOCK.",
        );
    }
    let reason = req.reason.trim();
    if reason.is_empty() {
        return api_err(StatusCode::BAD_REQUEST, "Alasan unlock wajib diisi.");
    }

    let row = sqlx::query(
        "SELECT session_token, session_id, tenant_id, student_id, violation_count
         FROM sessions
         WHERE session_token = $1 OR session_id::text = $1",
    )
    .bind(session_ref.trim())
    .fetch_optional(state.db.pool())
    .await;
    let Some(r) = row.ok().flatten() else {
        return api_err(StatusCode::NOT_FOUND, "Sesi tidak ditemukan.");
    };
    let tok: String = r.get(0);
    let sid: uuid::Uuid = r.get(1);
    let sess_tenant: uuid::Uuid = r.get(2);
    let student_id: String = r.get(3);
    let prev_vc: i64 = r.get(4);

    if auth.owner_type != "dinas" && sess_tenant != auth.tenant_id {
        return api_err(
            StatusCode::FORBIDDEN,
            "Tidak dapat membuka sesi tenant lain.",
        );
    }

    // Preserve violation_count intact per T5 spec!
    if let Err(e) = sqlx::query(
        "UPDATE sessions
         SET permanent_lock = FALSE, lock_status = 'ACTIVE', reviewed = TRUE,
             unlocked_at = NOW(), unlocked_by = $1, last_seen_ms = $2
         WHERE session_token = $3",
    )
    .bind(&auth.owner_id)
    .bind(now_ms())
    .bind(&tok)
    .execute(state.db.pool())
    .await
    {
        return api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string());
    }

    let _ = sqlx::query(
        "INSERT INTO admin_unlock_log (session_token, session_id, tenant_id, actor_id, reason, previous_violation_count)
         VALUES ($1,$2,$3,$4,$5,$6)",
    )
    .bind(&tok)
    .bind(sid)
    .bind(sess_tenant)
    .bind(&auth.owner_id)
    .bind(reason)
    .bind(prev_vc)
    .execute(state.db.pool())
    .await;

    let _ = write_audit_log(
        state.db.pool(),
        &auth.owner_id,
        &auth.owner_type,
        sess_tenant,
        "proctor.unlock",
        &sid.to_string(),
        json!({ "reason": reason, "violation_count_preserved": prev_vc }),
        &extract_client_ip(&headers),
        &extract_user_agent(&headers),
    )
    .await;

    broadcast_event(
        &state,
        "SESSION_UNLOCKED",
        json!({
            "session_id": sid,
            "session_token": tok,
            "student_id": student_id,
            "unlocked_by": auth.owner_id,
            "reason": reason,
            "violation_count": prev_vc
        }),
    );

    (
        StatusCode::OK,
        Json(json!({
            "status": "UNLOCKED",
            "session_id": sid,
            "permanent_lock": false,
            "reviewed": true,
            "violation_count": prev_vc,
            "unlocked_by": auth.owner_id
        })),
    )
        .into_response()
}

/// Fast polling endpoint for APK / `/ujian` overlay dismiss (<= 2s).
pub async fn get_session_lock_status(
    State(state): State<Arc<AppState>>,
    Path(session_ref): Path<String>,
) -> Response {
    let row = sqlx::query(
        "SELECT session_id, lock_status, permanent_lock, reviewed, violation_count, unlocked_at, unlocked_by
         FROM sessions WHERE session_token = $1 OR session_id::text = $1",
    )
    .bind(session_ref.trim())
    .fetch_optional(state.db.pool())
    .await;
    match row.ok().flatten() {
        Some(r) => (
            StatusCode::OK,
            [("cache-control", "no-store")],
            Json(json!({
                "session_id": r.get::<uuid::Uuid, _>(0),
                "lock_status": r.get::<String, _>(1),
                "permanent_lock": r.get::<bool, _>(2),
                "reviewed": r.get::<bool, _>(3),
                "violation_count": r.get::<i64, _>(4),
                "unlocked_at": r.get::<Option<chrono::DateTime<chrono::Utc>>, _>(5),
                "unlocked_by": r.get::<Option<String>, _>(6),
            })),
        )
            .into_response(),
        None => api_err(StatusCode::NOT_FOUND, "Sesi tidak ditemukan."),
    }
}

pub async fn supervisor_unlock(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(req): Json<SupervisorUnlockRequest>,
) -> Response {
    let input_hash = sha256_hex(req.supervisor_token.trim());
    let schools = match state.db.list_schools().await {
        Ok(s) => s,
        Err(e) => return api_err(StatusCode::INTERNAL_SERVER_ERROR, e),
    };
    match schools
        .into_iter()
        .find(|s| constant_time_eq(&s.supervisor_token_hash, &input_hash))
    {
        Some(sch) => {
            if let Some(tok) = extract_bearer(&headers) {
                let _ = state.db.update_session_status(&tok, "ACTIVE", None).await;
            }
            broadcast_event(
                &state,
                "supervisor_unlock",
                json!({ "student_id": req.student_id, "school": sch.name }),
            );
            (
                StatusCode::OK,
                Json(json!({ "status": "UNLOCKED", "supervisor_name": format!("Pengawas {}", sch.name) })),
            )
                .into_response()
        }
        None => api_err(StatusCode::UNAUTHORIZED, "Token pengawas tidak valid."),
    }
}

// ---------- Public Web CBT & ExamBrowser (/ujian) Endpoints ----------

pub async fn get_public_exam(
    State(state): State<Arc<AppState>>,
    Path(exam_id): Path<String>,
) -> Response {
    match state.db.find_exam_by_id(&exam_id).await {
        Ok(Some(exam)) => {
            let (_, _, _, questions) =
                sanitize_questions_slice(&exam, 1, exam.questions.len().max(1));
            (
                StatusCode::OK,
                Json(json!({
                    "id": exam.id,
                    "title": exam.title,
                    "subject": exam.subject,
                    "duration_minutes": exam.duration_minutes,
                    "total_questions": questions.len(),
                    "chunk_size": 5,
                    "questions": questions
                })),
            )
                .into_response()
        }
        Ok(None) => api_err(StatusCode::NOT_FOUND, "Ujian tidak ditemukan."),
        Err(e) => api_err(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

pub async fn get_public_exam_manifest(
    State(state): State<Arc<AppState>>,
    Path(exam_id): Path<String>,
) -> Response {
    match state.db.find_exam_by_id(&exam_id).await {
        Ok(Some(exam)) => (StatusCode::OK, Json(build_manifest(&exam))).into_response(),
        Ok(None) => api_err(StatusCode::NOT_FOUND, "Ujian tidak ditemukan."),
        Err(e) => api_err(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

pub async fn get_public_exam_chunk(
    State(state): State<Arc<AppState>>,
    Path(exam_id): Path<String>,
    Query(query): Query<ChunkQuery>,
) -> Response {
    match state.db.find_exam_by_id(&exam_id).await {
        Ok(Some(exam)) => {
            let start = query.start.unwrap_or(1);
            let limit = query.limit.unwrap_or(5);
            let (chunk_index, start_num, end_num, questions) =
                sanitize_questions_slice(&exam, start, limit);
            (
                StatusCode::OK,
                Json(json!({
                    "exam_id": exam.id,
                    "chunk_index": chunk_index,
                    "start": start_num,
                    "end": end_num,
                    "total_questions": exam.questions.len(),
                    "questions": questions
                })),
            )
                .into_response()
        }
        Ok(None) => api_err(StatusCode::NOT_FOUND, "Ujian tidak ditemukan."),
        Err(e) => api_err(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

pub async fn submit_public_exam(
    State(state): State<Arc<AppState>>,
    Path(exam_id): Path<String>,
    Json(req): Json<PublicSubmitRequest>,
) -> Response {
    let student_name = if req.student_name.trim().is_empty() {
        format!("Peserta {}", req.student_id.trim())
    } else {
        req.student_name.trim().to_string()
    };
    match state
        .db
        .save_answers_and_grade(
            &exam_id,
            &req.student_id,
            &student_name,
            &req.answers,
            None,
            "EXAMBROWSER_WEB",
        )
        .await
    {
        Ok(sub) => {
            broadcast_event(&state, "web_submission", json!(sub));
            (
                StatusCode::OK,
                Json(json!({ "status": "SUBMITTED", "submission": sub })),
            )
                .into_response()
        }
        Err(e) => api_err(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

pub async fn ocr_essay_photo(
    State(state): State<Arc<AppState>>,
    Json(req): Json<OcrRequest>,
) -> Response {
    let key = active_gemini_key(&state).await;
    let res = tokio::task::spawn_blocking(move || {
        run_educational_ocr(
            &req.image_b64,
            &req.subject_hint,
            &req.question_prompt,
            key.as_deref(),
        )
    })
    .await;

    match res {
        Ok(Ok(ocr)) => (StatusCode::OK, Json(ocr)).into_response(),
        Ok(Err(e)) => api_err(StatusCode::BAD_REQUEST, e),
        Err(e) => api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

// ---------- Admin, Analytics, Essay AI Grader & Settings ----------

pub async fn admin_bootstrap(State(state): State<Arc<AppState>>) -> Response {
    let gemini_enabled = active_gemini_key(&state).await.is_some();
    let schools = state.db.list_schools().await.unwrap_or_default();
    let users = state.db.list_users().await.unwrap_or_default();
    let exams = state.db.list_exams().await.unwrap_or_default();
    let sessions = state.db.list_sessions().await.unwrap_or_default();
    let alerts = state.db.list_alerts().await.unwrap_or_default();
    let submissions = state.db.list_submissions().await.unwrap_or_default();
    let essay_answers = state.db.list_essay_answers().await.unwrap_or_default();
    let analytics = state.db.get_violation_analytics().await.ok();

    (
        StatusCode::OK,
        Json(json!({
            "schools": schools,
            "users": users,
            "exams": exams,
            "sessions": sessions,
            "alerts": alerts,
            "submissions": submissions,
            "essay_answers": essay_answers,
            "analytics": analytics,
            "gemini_enabled": gemini_enabled,
        })),
    )
        .into_response()
}

pub async fn get_analytics(State(state): State<Arc<AppState>>) -> Response {
    match state.db.get_violation_analytics().await {
        Ok(a) => (StatusCode::OK, Json(a)).into_response(),
        Err(e) => api_err(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

pub async fn save_gemini_settings(
    State(state): State<Arc<AppState>>,
    Json(req): Json<GeminiSettingsRequest>,
) -> Response {
    match state
        .db
        .set_setting("gemini_api_key", req.api_key.trim())
        .await
    {
        Ok(()) => (
            StatusCode::OK,
            Json(json!({ "status": "OK", "gemini_enabled": !req.api_key.trim().is_empty() })),
        )
            .into_response(),
        Err(e) => api_err(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

pub async fn grade_essay_endpoint(
    State(state): State<Arc<AppState>>,
    Json(req): Json<GradeEssayRequest>,
) -> Response {
    let key = active_gemini_key(&state).await;
    let exam = match state.db.find_exam_by_id(&req.exam_id).await {
        Ok(Some(e)) => e,
        _ => return api_err(StatusCode::NOT_FOUND, "Ujian tidak ditemukan."),
    };
    let q = match exam.questions.iter().find(|x| x.id == req.question_id) {
        Some(q) => q.clone(),
        None => return api_err(StatusCode::NOT_FOUND, "Soal tidak ditemukan."),
    };
    let stored = state
        .db
        .get_answer_row(&req.exam_id, &req.student_id, &req.question_id)
        .await
        .ok()
        .flatten()
        .unwrap_or_default();

    let question_prompt = q.prompt;
    let expected_answer = q.correct_answer.unwrap_or_default();
    let rubric = q.rubric_keywords;
    let max_score = q.max_score;
    let student_text = req.student_text.unwrap_or(stored.0);
    let ocr_text = req.ocr_text.unwrap_or(stored.2);
    let img_b64 = req.answer_image_b64.or(if stored.1.is_empty() {
        None
    } else {
        Some(stored.1)
    });

    let res = tokio::task::spawn_blocking(move || {
        grade_essay(
            &question_prompt,
            &expected_answer,
            &rubric,
            max_score,
            &student_text,
            &ocr_text,
            img_b64.as_deref(),
            key.as_deref(),
        )
    })
    .await;

    match res {
        Ok(Ok(grade)) => {
            let _ = state
                .db
                .save_answer_ai_grade(&req.exam_id, &req.student_id, &req.question_id, &grade)
                .await;
            broadcast_event(
                &state,
                "essay_graded",
                json!({ "student_id": req.student_id, "question_id": req.question_id, "score": grade.score_0_to_100 }),
            );
            (StatusCode::OK, Json(grade)).into_response()
        }
        Ok(Err(e)) => api_err(StatusCode::BAD_REQUEST, e),
        Err(e) => api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

pub async fn admin_stream(
    State(state): State<Arc<AppState>>,
) -> Sse<impl tokio_stream::Stream<Item = Result<Event, Infallible>>> {
    let rx = state.tx.subscribe();
    let stream = BroadcastStream::new(rx).filter_map(|res| match res {
        Ok(msg) => Some(Ok(Event::default().data(msg))),
        Err(_) => None,
    });
    Sse::new(stream).keep_alive(KeepAlive::default())
}

pub async fn create_school(
    State(state): State<Arc<AppState>>,
    Json(req): Json<CreateSchoolRequest>,
) -> Response {
    if req.name.trim().is_empty() || req.domain.trim().is_empty() {
        return api_err(
            StatusCode::BAD_REQUEST,
            "Nama dan domain sekolah wajib diisi.",
        );
    }
    match state
        .db
        .create_school(
            &req.name,
            &req.domain,
            req.strict_face_match,
            &req.local_face_key_mode,
        )
        .await
    {
        Ok(sch) => (StatusCode::OK, Json(sch)).into_response(),
        Err(e) => api_err(StatusCode::BAD_REQUEST, e),
    }
}

pub async fn update_school(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    Json(req): Json<UpdateSchoolRequest>,
) -> Response {
    match state
        .db
        .update_school(
            &id,
            req.name,
            req.domain,
            req.strict_face_match,
            req.local_face_key_mode,
        )
        .await
    {
        Ok(sch) => (StatusCode::OK, Json(sch)).into_response(),
        Err(e) => api_err(StatusCode::BAD_REQUEST, e),
    }
}

pub async fn rotate_school_key(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> Response {
    match state.db.rotate_school_keys(&id).await {
        Ok(sch) => (StatusCode::OK, Json(sch)).into_response(),
        Err(e) => api_err(StatusCode::BAD_REQUEST, e),
    }
}

pub async fn list_users(State(state): State<Arc<AppState>>) -> Response {
    match state.db.list_users().await {
        Ok(users) => (StatusCode::OK, Json(users)).into_response(),
        Err(e) => api_err(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

pub async fn create_user(
    State(state): State<Arc<AppState>>,
    Json(req): Json<UpsertUserRequest>,
) -> Response {
    if req.user_code.trim().is_empty()
        || req.full_name.trim().is_empty()
        || req.school_id.trim().is_empty()
    {
        return api_err(
            StatusCode::BAD_REQUEST,
            "Sekolah, NIS/NIP, dan Nama Lengkap wajib diisi.",
        );
    }
    let (thumb, emb) = match req.face_image_b64.as_deref() {
        Some(raw) if !raw.trim().is_empty() => match process_face_image(raw) {
            Ok(p) => (Some(p.thumbnail_data_uri), Some(p.embedding)),
            Err(e) => return api_err(StatusCode::BAD_REQUEST, e),
        },
        _ => (None, None),
    };
    match state
        .db
        .create_user(
            &req.school_id,
            &req.user_code,
            &req.full_name,
            &req.email,
            &req.phone,
            &req.role,
            &req.class_name,
            &req.subject_specialty,
            &req.lms_question_bank_url,
            &req.lms_api_key,
            &req.status,
            thumb,
            emb,
        )
        .await
    {
        Ok(user) => {
            broadcast_event(&state, "user_updated", json!({ "id": user.id }));
            (StatusCode::OK, Json(user)).into_response()
        }
        Err(e) => api_err(StatusCode::BAD_REQUEST, e),
    }
}

pub async fn update_user(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    Json(req): Json<UpsertUserRequest>,
) -> Response {
    let (thumb, emb) = match req.face_image_b64.as_deref() {
        Some(raw) if !raw.trim().is_empty() => match process_face_image(raw) {
            Ok(p) => (Some(p.thumbnail_data_uri), Some(p.embedding)),
            Err(e) => return api_err(StatusCode::BAD_REQUEST, e),
        },
        _ => (None, None),
    };
    match state
        .db
        .update_user(
            &id,
            &req.school_id,
            &req.user_code,
            &req.full_name,
            &req.email,
            &req.phone,
            &req.role,
            &req.class_name,
            &req.subject_specialty,
            &req.lms_question_bank_url,
            &req.lms_api_key,
            &req.status,
            thumb,
            emb,
        )
        .await
    {
        Ok(user) => {
            broadcast_event(&state, "user_updated", json!({ "id": user.id }));
            (StatusCode::OK, Json(user)).into_response()
        }
        Err(e) => api_err(StatusCode::BAD_REQUEST, e),
    }
}

pub async fn delete_user(State(state): State<Arc<AppState>>, Path(id): Path<String>) -> Response {
    match state.db.delete_user(&id).await {
        Ok(true) => (StatusCode::OK, Json(json!({ "status": "DELETED" }))).into_response(),
        Ok(false) => api_err(StatusCode::NOT_FOUND, "User tidak ditemukan."),
        Err(e) => api_err(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

pub async fn verify_user_face_test(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    Json(req): Json<FaceTestRequest>,
) -> Response {
    let candidate = match process_face_image(&req.image_b64) {
        Ok(p) => p,
        Err(e) => return api_err(StatusCode::BAD_REQUEST, e),
    };
    let user = match state.db.find_user_by_id(&id).await {
        Ok(Some(u)) => u,
        Ok(None) => return api_err(StatusCode::NOT_FOUND, "User tidak ditemukan."),
        Err(e) => return api_err(StatusCode::INTERNAL_SERVER_ERROR, e),
    };
    let master = match user.face_embedding {
        Some(m) => m,
        None => {
            return api_err(
                StatusCode::BAD_REQUEST,
                "User belum memiliki foto wajah master.",
            )
        }
    };
    match cosine_similarity(&master, &candidate.embedding) {
        Ok(sim) => (
            StatusCode::OK,
            Json(json!({
                "matched": sim >= req.threshold,
                "similarity": sim,
                "threshold": req.threshold,
                "embedding_dim": master.len(),
                "message": if sim >= req.threshold {
                    format!("COCOK! Kemiripan {:.1}% (≥ {:.0}%)", sim * 100.0, req.threshold * 100.0)
                } else {
                    format!("TIDAK COCOK! Kemiripan {:.1}% (< {:.0}%)", sim * 100.0, req.threshold * 100.0)
                }
            })),
        )
            .into_response(),
        Err(e) => api_err(StatusCode::BAD_REQUEST, e),
    }
}

pub async fn rotate_teacher_key(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> Response {
    match state.db.rotate_teacher_api_key(&id).await {
        Ok(u) => (StatusCode::OK, Json(u)).into_response(),
        Err(e) => api_err(StatusCode::BAD_REQUEST, e),
    }
}

pub async fn update_school_lms(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    Json(req): Json<UpdateSchoolLmsRequest>,
) -> Response {
    let trimmed_url = req.lms_webhook_url.trim();
    if !trimmed_url.is_empty() {
        let allowlist = crate::ssrf::load_lms_allowlist();
        if let Err(reason) = crate::ssrf::validate_outbound_url(trimmed_url, &allowlist).await {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "status": "ERROR", "code": "SSRF_BLOCKED", "message": reason })),
            )
                .into_response();
        }
    }
    if !req.lms_webhook_api_key.trim().is_empty() {
        let kek = load_kek("WEBHOOK_KEK");
        if let Ok(enc) =
            crate::crypto::encrypt_with_kek(&kek, req.lms_webhook_api_key.trim().as_bytes())
        {
            let _ =
                sqlx::query("UPDATE schools SET lms_webhook_secret_encrypted = $1 WHERE id = $2")
                    .bind(enc)
                    .bind(&id)
                    .execute(state.db.pool())
                    .await;
        }
    }
    match state
        .db
        .update_school_lms_config(&id, trimmed_url, &req.lms_webhook_api_key)
        .await
    {
        Ok(sch) => (StatusCode::OK, Json(sch)).into_response(),
        Err(e) => api_err(StatusCode::BAD_REQUEST, e),
    }
}

fn auth_err(err: (StatusCode, &'static str, &'static str)) -> Response {
    (
        err.0,
        Json(json!({ "status": "ERROR", "code": err.1, "message": err.2 })),
    )
        .into_response()
}

pub async fn list_api_keys_endpoint(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<std::collections::HashMap<String, String>>,
) -> Response {
    let auth = match authenticate_key(
        state.db.pool(),
        &headers,
        "/api/v1/admin/api-keys",
        "admin:api_keys:read",
    )
    .await
    {
        Ok(a) => a,
        Err(e) => return auth_err(e),
    };
    let is_dinas = auth.owner_type == "dinas";
    let tenant_filter = if is_dinas { None } else { Some(auth.tenant_id) };
    let owner_filter = query
        .get("owner_type")
        .map(|s| s.as_str())
        .filter(|s| !s.is_empty());
    match list_api_keys(state.db.pool(), tenant_filter, owner_filter).await {
        Ok(keys) => (StatusCode::OK, Json(json!({ "api_keys": keys }))).into_response(),
        Err(e) => api_err(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

pub async fn create_api_key_endpoint(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(req): Json<CreateApiKeyRequest>,
) -> Response {
    let auth = match authenticate_key(
        state.db.pool(),
        &headers,
        "/api/v1/admin/api-keys",
        "admin:api_keys:write",
    )
    .await
    {
        Ok(a) => a,
        Err(e) => return auth_err(e),
    };
    let allowed_types = ["school", "teacher", "lms", "proctor", "dinas"];
    if !allowed_types.contains(&req.owner_type.as_str()) {
        return api_err(StatusCode::BAD_REQUEST, "owner_type tidak valid.");
    }
    if req.owner_type == "dinas" && auth.owner_type != "dinas" {
        return api_err(
            StatusCode::FORBIDDEN,
            "Hanya SUPER_ADMIN Dinas yang dapat membuat key dinas.",
        );
    }
    let tenant_id = if auth.owner_type == "dinas" {
        req.tenant_id.unwrap_or(auth.tenant_id)
    } else {
        auth.tenant_id
    };
    match create_api_key(
        state.db.pool(),
        &req.owner_type,
        &req.owner_id,
        tenant_id,
        req.scopes,
        req.custom_prefix.as_deref(),
    )
    .await
    {
        Ok((meta, plaintext)) => {
            let _ = write_audit_log(
                state.db.pool(),
                &auth.owner_id,
                &auth.owner_type,
                auth.tenant_id,
                "api_key.create",
                &meta.id.to_string(),
                json!({ "owner_type": meta.owner_type, "owner_id": meta.owner_id, "prefix": meta.prefix }),
                &extract_client_ip(&headers),
                &extract_user_agent(&headers),
            )
            .await;
            (
                StatusCode::OK,
                Json(json!({ "key": meta, "api_key": plaintext, "warning": "Simpan key sekarang; hanya ditampilkan sekali." })),
            )
                .into_response()
        }
        Err(e) => api_err(StatusCode::BAD_REQUEST, e),
    }
}

pub async fn rotate_api_key_endpoint(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<uuid::Uuid>,
) -> Response {
    let auth = match authenticate_key(
        state.db.pool(),
        &headers,
        "/api/v1/admin/api-keys/rotate",
        "admin:api_keys:write",
    )
    .await
    {
        Ok(a) => a,
        Err(e) => return auth_err(e),
    };
    match rotate_api_key(state.db.pool(), id).await {
        Ok((meta, plaintext)) => {
            let _ = write_audit_log(
                state.db.pool(),
                &auth.owner_id,
                &auth.owner_type,
                auth.tenant_id,
                "api_key.rotate",
                &meta.id.to_string(),
                json!({ "new_prefix": meta.prefix }),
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
        Err(e) => api_err(StatusCode::NOT_FOUND, e),
    }
}

pub async fn revoke_api_key_endpoint(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<uuid::Uuid>,
) -> Response {
    let auth = match authenticate_key(
        state.db.pool(),
        &headers,
        "/api/v1/admin/api-keys/revoke",
        "admin:api_keys:write",
    )
    .await
    {
        Ok(a) => a,
        Err(e) => return auth_err(e),
    };
    match revoke_api_key(state.db.pool(), id).await {
        Ok(meta) => {
            let _ = write_audit_log(
                state.db.pool(),
                &auth.owner_id,
                &auth.owner_type,
                auth.tenant_id,
                "api_key.revoke",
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
        Err(e) => api_err(StatusCode::NOT_FOUND, e),
    }
}

/// Inbound LMS API: External school LMS calls this with `X-LMS-Api-Key` to read CBT exam schedules.
#[allow(dead_code)]
pub async fn get_lms_schedules(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<std::collections::HashMap<String, String>>,
) -> Response {
    let auth = if crate::auth::extract_api_key_header(&headers).is_some() {
        match authenticate_key(
            state.db.pool(),
            &headers,
            "/api/v1/lms/schedules",
            "lms:schedule:read",
        )
        .await
        {
            Ok(a) => a,
            Err(e) => return auth_err(e),
        }
    } else if let Some(raw) = extract_bearer(&headers).or_else(|| query.get("api_key").cloned()) {
        match crate::auth::authenticate_raw_key(
            state.db.pool(),
            &raw,
            &headers,
            "/api/v1/lms/schedules",
            "lms:schedule:read",
        )
        .await
        {
            Ok(a) => a,
            Err(e) => return auth_err(e),
        }
    } else {
        return api_err(
            StatusCode::UNAUTHORIZED,
            "Header X-LMS-Api-Key wajib dikirim.",
        );
    };
    let school_code = school_code_for_tenant_id(state.db.pool(), auth.tenant_id)
        .await
        .unwrap_or_default();
    let school = match state.db.find_school_by_id(&school_code).await {
        Ok(Some(s)) => s,
        _ => {
            return api_err(
                StatusCode::UNAUTHORIZED,
                "LMS Schedule API Key tidak valid.",
            )
        }
    };
    match state.db.list_schedules_for_school(&school.id).await {
        Ok(schedules) => (
            StatusCode::OK,
            [("cache-control", "no-store")],
            Json(json!({
                "schema_version": "1.0",
                "status": "OK",
                "school_id": school.id,
                "school_name": school.name,
                "total": schedules.len(),
                "schedules": schedules
            })),
        )
            .into_response(),
        Err(e) => api_err(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

/// T11 (v2.1.0 skeleton only): Full webhook push delivery deferred to v2.2.0.
pub async fn push_schedules_to_lms(
    State(_state): State<Arc<AppState>>,
    Path(_id): Path<String>,
) -> Response {
    (
        StatusCode::NOT_IMPLEMENTED,
        Json(json!({
            "status": "NOT_IMPLEMENTED",
            "message": "LMS push webhook deferred to v2.2.0. Use GET /api/v1/lms/schedules (pull API) in v2.1.0.",
            "doc": "/docs/LMS_WEBHOOK_CONTRACT.md",
            "target_version": "2.2.0"
        })),
    )
        .into_response()
}

/// Teacher API (`X-Teacher-Api-Key`): list exams created by this specific teacher.
pub async fn teacher_list_exams(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Response {
    let auth = match authenticate_key(
        state.db.pool(),
        &headers,
        "/api/v1/teacher/exams",
        "teacher:exam:read",
    )
    .await
    {
        Ok(a) => a,
        Err(e) => return auth_err(e),
    };
    let teacher = match state.db.find_user_by_id(&auth.owner_id).await {
        Ok(Some(u)) => u.user,
        _ => return api_err(StatusCode::UNAUTHORIZED, "Teacher tidak ditemukan."),
    };
    match state.db.list_exams_by_teacher(&teacher.id).await {
        Ok(exams) => (
            StatusCode::OK,
            Json(json!({ "teacher": teacher.full_name, "subject": teacher.subject_specialty, "exams": exams })),
        )
            .into_response(),
        Err(e) => api_err(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

/// Teacher API (`X-Teacher-Api-Key`): create/update exam owned by this teacher.
pub async fn teacher_create_exam(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(mut req): Json<CreateExamRequest>,
) -> Response {
    let auth = match authenticate_key(
        state.db.pool(),
        &headers,
        "/api/v1/teacher/exams",
        "teacher:exam:write",
    )
    .await
    {
        Ok(a) => a,
        Err(e) => return auth_err(e),
    };
    let teacher = match state.db.find_user_by_id(&auth.owner_id).await {
        Ok(Some(u)) => u.user,
        _ => return api_err(StatusCode::UNAUTHORIZED, "Teacher tidak ditemukan."),
    };
    // SEC-12: Reject spoofed created_by_user_id != authenticated teacher
    if !req.created_by_user_id.trim().is_empty() && req.created_by_user_id.trim() != teacher.id {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({ "status": "ERROR", "code": "RBAC_VIOLATION", "message": "Tidak dapat membuat ujian atas nama guru lain." })),
        )
            .into_response();
    }
    req.school_id = teacher.school_id;
    req.created_by_user_id = teacher.id;
    req.teacher_name = teacher.full_name;
    let id = req
        .id
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| format!("EX-2026-{}", generate_random_hex(3).to_ascii_uppercase()));
    let record = ExamRecord {
        id,
        school_id: req.school_id,
        title: req.title,
        subject: if req.subject.is_empty() {
            teacher.subject_specialty
        } else {
            req.subject
        },
        duration_minutes: req.duration_minutes.max(5),
        is_active: true,
        created_by_user_id: req.created_by_user_id,
        teacher_name: req.teacher_name,
        target_classes: req.target_classes,
        room_name: req.room_name,
        scheduled_start_iso: req.scheduled_start_iso,
        scheduled_end_iso: req.scheduled_end_iso,
        questions: req.questions,
        created_at_ms: now_ms(),
    };
    match state.db.create_exam(record).await {
        Ok(ex) => (StatusCode::OK, Json(ex)).into_response(),
        Err(e) => api_err(StatusCode::BAD_REQUEST, e),
    }
}

/// Pulls question bank JSON from a teacher's own LMS endpoint using the teacher's LMS API Key.
pub async fn teacher_pull_lms_questions(
    State(state): State<Arc<AppState>>,
    Json(req): Json<TeacherPullLmsRequest>,
) -> Response {
    if req.demo_fallback.unwrap_or(false) {
        let sample: Vec<ExamQuestion> = serde_json::from_value(json!([
            {
                "id": format!("lms-{}", generate_random_hex(2)),
                "prompt": "Hasil dari integral ∫ 2x dx adalah ...",
                "prompt_html": "<p><strong>[Impor LMS]</strong> Tentukan hasil integral tak tentu berikut:</p>",
                "math_latex": "\\int 2x\\,dx = ?",
                "question_type": "multiple_choice",
                "options": [
                    { "key": "A", "label": "x² + C", "math_latex": "x^2 + C" },
                    { "key": "B", "label": "2x² + C", "math_latex": "2x^2 + C" },
                    { "key": "C", "label": "x + C", "math_latex": "x + C" },
                    { "key": "D", "label": "2 + C", "math_latex": "2 + C" }
                ],
                "correct_answer": "A",
                "max_score": 5.0
            },
            {
                "id": format!("lms-{}", generate_random_hex(2)),
                "prompt": "Jelaskan Hukum II Newton (F = m·a) dan beri contoh perhitungan gaya! (Boleh foto coretan)",
                "prompt_html": "<p><strong>[Impor LMS Essay]</strong> Jelaskan <strong>Hukum II Newton</strong> beserta contoh soal dan perhitungannya!</p>",
                "math_latex": "F = m \\cdot a",
                "question_type": "essay",
                "options": [],
                "correct_answer": "Gaya total sama dengan massa dikali percepatan (F = m * a). Contoh: massa 2 kg percepatan 3 m/s² menghasilkan gaya 6 N.",
                "rubric_keywords": ["massa", "percepatan", "F = m", "Newton"],
                "max_score": 15.0,
                "allow_photo_answer": true
            }
        ]))
        .unwrap();
        return (
            StatusCode::OK,
            Json(json!({ "status": "OK", "source": "LMS_DEMO_SIMULATION", "count": sample.len(), "questions": sample })),
        )
            .into_response();
    }

    let (mut url, mut api_key) = (
        req.lms_url.unwrap_or_default().trim().to_string(),
        req.lms_api_key.unwrap_or_default().trim().to_string(),
    );
    if let Some(tid) = req.teacher_id {
        if let Ok(Some(t)) = state.db.find_user_by_id(&tid).await {
            if url.is_empty() {
                url = t.user.lms_question_bank_url;
            }
            if api_key.is_empty() {
                api_key = t.user.lms_api_key;
            }
        }
    }
    if url.is_empty() {
        return api_err(
            StatusCode::BAD_REQUEST,
            "URL Bank Soal LMS guru wajib diisi.",
        );
    }

    let allowlist = crate::ssrf::load_lms_allowlist();
    let (_status, body_bytes) = match crate::ssrf::safe_fetch(
        &url,
        &allowlist,
        if api_key.is_empty() {
            None
        } else {
            Some(&api_key)
        },
    )
    .await
    {
        Ok(res) => res,
        Err((true, reason)) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "status": "ERROR", "code": "SSRF_BLOCKED", "message": reason })),
            )
                .into_response();
        }
        Err((false, reason)) => return api_err(StatusCode::BAD_GATEWAY, reason),
    };

    let val: Value = match serde_json::from_slice(&body_bytes) {
        Ok(v) => v,
        Err(e) => {
            return api_err(
                StatusCode::BAD_GATEWAY,
                format!("Respons LMS bukan JSON valid: {e}"),
            )
        }
    };
    let arr_val = if val.is_array() {
        val
    } else if let Some(q) = val.get("questions") {
        q.clone()
    } else {
        return api_err(
            StatusCode::BAD_GATEWAY,
            "Format JSON LMS harus berupa array soal atau objek { \"questions\": [...] }",
        );
    };
    match serde_json::from_value::<Vec<ExamQuestion>>(arr_val) {
        Ok(questions) => (
            StatusCode::OK,
            Json(json!({ "status": "OK", "source": "EXTERNAL_LMS", "count": questions.len(), "questions": questions })),
        )
            .into_response(),
        Err(e) => api_err(StatusCode::BAD_GATEWAY, format!("Skema soal LMS tidak cocok: {e}")),
    }
}

pub async fn create_exam(
    State(state): State<Arc<AppState>>,
    Json(req): Json<CreateExamRequest>,
) -> Response {
    if req.title.trim().is_empty() || req.school_id.trim().is_empty() {
        return api_err(
            StatusCode::BAD_REQUEST,
            "Sekolah dan judul ujian wajib diisi.",
        );
    }
    let id = req
        .id
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| format!("EX-2026-{}", generate_random_hex(3).to_ascii_uppercase()));
    let record = ExamRecord {
        id,
        school_id: req.school_id,
        title: req.title,
        subject: req.subject,
        duration_minutes: req.duration_minutes.max(5),
        is_active: true,
        created_by_user_id: req.created_by_user_id,
        teacher_name: req.teacher_name,
        target_classes: req.target_classes,
        room_name: req.room_name,
        scheduled_start_iso: req.scheduled_start_iso,
        scheduled_end_iso: req.scheduled_end_iso,
        questions: req.questions,
        created_at_ms: now_ms(),
    };
    match state.db.create_exam(record).await {
        Ok(ex) => {
            broadcast_event(
                &state,
                "exam_scheduled",
                json!({ "exam_id": ex.id, "title": ex.title }),
            );
            (StatusCode::OK, Json(ex)).into_response()
        }
        Err(e) => api_err(StatusCode::BAD_REQUEST, e),
    }
}

pub async fn delete_exam(State(state): State<Arc<AppState>>, Path(id): Path<String>) -> Response {
    match state.db.delete_exam(&id).await {
        Ok(true) => (StatusCode::OK, Json(json!({ "status": "DELETED" }))).into_response(),
        Ok(false) => api_err(StatusCode::NOT_FOUND, "Ujian tidak ditemukan."),
        Err(e) => api_err(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

pub async fn generate_questions_ai(
    State(state): State<Arc<AppState>>,
    Json(req): Json<GenerateQuestionsRequest>,
) -> Response {
    let Some(api_key) = active_gemini_key(&state).await else {
        return api_err(
            StatusCode::BAD_REQUEST,
            "GEMINI_API_KEY belum diset. Masukkan di menu Sekolah & API Key.",
        );
    };
    let res = tokio::task::spawn_blocking(move || {
        generate_questions_with_gemini(&api_key, &req.topic, &req.level, req.count)
    })
    .await;

    match res {
        Ok(Ok(questions)) => {
            (StatusCode::OK, Json(json!({ "questions": questions }))).into_response()
        }
        Ok(Err(e)) => api_err(StatusCode::BAD_GATEWAY, e),
        Err(e) => api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}
