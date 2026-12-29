use crate::auth::{authenticate_key, school_code_for_tenant_id};
use crate::crypto::generate_random_hex;
use crate::db::now_ms;
use crate::excel::{build_question_bank_template_xlsx, parse_xlsx_generic_rows};
use crate::models::{ExamOption, ExamQuestion};
use crate::routes::AppState;
use axum::{
    extract::{Multipart, Path, State},
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use serde::Deserialize;
use serde_json::json;
use sha2::{Digest, Sha256};
use sqlx::Row;
use std::collections::HashMap;
use std::sync::Arc;
use uuid::Uuid;

#[derive(Debug, Deserialize)]
pub struct CreateBankRequest {
    pub name: String,
    #[serde(default)]
    pub subject: String,
}

#[derive(Debug, Deserialize)]
pub struct CreateExamFromBankRequest {
    pub title: String,
    pub exam_question_count: usize,
    #[serde(default = "default_dur")]
    pub duration_minutes: i64,
    #[serde(default = "default_lang")]
    pub language: String,
}

fn default_dur() -> i64 {
    60
}

fn default_lang() -> String {
    "id".to_string()
}

/// Interpretasi A pool rule (SEC-53, SEC-54, SEC-55):
/// - `< 1.0x`: hard block `INSUFFICIENT_POOL`
/// - `1.0x .. < 1.5x`: soft warning
/// - `>= 1.5x`: safe (no warning)
pub fn evaluate_pool_rule(
    bank_count: usize,
    exam_count: usize,
) -> Result<Option<&'static str>, &'static str> {
    if exam_count == 0 || bank_count < exam_count {
        return Err("INSUFFICIENT_POOL");
    }
    let ratio = bank_count as f64 / exam_count as f64;
    if ratio < 1.5 {
        Ok(Some("Pool rendah, risiko pengulangan tinggi"))
    } else {
        Ok(None)
    }
}

/// Deterministic Fisher-Yates shuffle seeded by SHA-256(seed_material).
fn deterministic_shuffle<T>(items: &mut [T], seed_material: &str) {
    let mut state_bytes = Sha256::digest(seed_material.as_bytes()).to_vec();
    let len = items.len();
    for i in (1..len).rev() {
        let mut h = Sha256::new();
        h.update(&state_bytes);
        h.update((i as u64).to_le_bytes());
        state_bytes = h.finalize().to_vec();
        let mut idx_bytes = [0u8; 8];
        idx_bytes.copy_from_slice(&state_bytes[..8]);
        let j = (u64::from_le_bytes(idx_bytes) as usize) % (i + 1);
        items.swap(i, j);
    }
}

/// Computes per-session unique question_order + option_order map (SEC-56).
pub fn compute_session_scramble(
    session_id: &str,
    student_id: &str,
    exam_id: &str,
    questions: &[ExamQuestion],
) -> (Vec<String>, HashMap<String, Vec<String>>) {
    let mut q_ids: Vec<String> = questions.iter().map(|q| q.id.clone()).collect();
    deterministic_shuffle(
        &mut q_ids,
        &format!("q|{session_id}|{student_id}|{exam_id}"),
    );

    let mut opt_map = HashMap::new();
    for q in questions {
        if !q.options.is_empty() {
            let mut keys: Vec<String> = q.options.iter().map(|o| o.key.clone()).collect();
            deterministic_shuffle(
                &mut keys,
                &format!("opt|{session_id}|{student_id}|{exam_id}|{}", q.id),
            );
            opt_map.insert(q.id.clone(), keys);
        }
    }
    (q_ids, opt_map)
}

fn err_resp(err: (StatusCode, &'static str, &'static str)) -> Response {
    (
        err.0,
        Json(json!({ "status": "ERROR", "code": err.1, "message": err.2 })),
    )
        .into_response()
}

/// GET /api/v1/teacher/question-banks
pub async fn list_question_banks(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Response {
    let auth = match authenticate_key(
        state.db.pool(),
        &headers,
        "/api/v1/teacher/question-banks",
        "teacher:question_bank:read",
    )
    .await
    {
        Ok(a) => a,
        Err(e) => return err_resp(e),
    };
    let rows = sqlx::query(
        "SELECT b.id, b.name, b.subject, b.created_at, COUNT(q.id) AS q_count
         FROM question_banks b
         LEFT JOIN bank_questions q ON q.bank_id = b.id
         WHERE b.tenant_id = $1 AND b.teacher_id = $2
         GROUP BY b.id
         ORDER BY b.created_at DESC",
    )
    .bind(auth.tenant_id)
    .bind(&auth.owner_id)
    .fetch_all(state.db.pool())
    .await
    .unwrap_or_default();

    let banks: Vec<_> = rows
        .into_iter()
        .map(|r| {
            json!({
                "id": r.get::<Uuid, _>(0),
                "name": r.get::<String, _>(1),
                "subject": r.get::<String, _>(2),
                "created_at": r.get::<chrono::DateTime<chrono::Utc>, _>(3),
                "question_count": r.get::<i64, _>(4),
            })
        })
        .collect();
    (StatusCode::OK, Json(json!({ "banks": banks }))).into_response()
}

/// POST /api/v1/teacher/question-banks
pub async fn create_question_bank(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(req): Json<CreateBankRequest>,
) -> Response {
    let auth = match authenticate_key(
        state.db.pool(),
        &headers,
        "/api/v1/teacher/question-banks",
        "teacher:question_bank:write",
    )
    .await
    {
        Ok(a) => a,
        Err(e) => return err_resp(e),
    };
    if req.name.trim().is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "status": "ERROR", "message": "Nama bank soal wajib diisi." })),
        )
            .into_response();
    }
    let id = Uuid::new_v4();
    let res = sqlx::query(
        "INSERT INTO question_banks (id, teacher_id, tenant_id, name, subject) VALUES ($1,$2,$3,$4,$5)",
    )
    .bind(id)
    .bind(&auth.owner_id)
    .bind(auth.tenant_id)
    .bind(req.name.trim())
    .bind(req.subject.trim())
    .execute(state.db.pool())
    .await;
    match res {
        Ok(_) => (
            StatusCode::OK,
            Json(json!({ "id": id, "name": req.name.trim(), "subject": req.subject.trim(), "question_count": 0 })),
        )
            .into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "status": "ERROR", "message": e.to_string() })),
        )
            .into_response(),
    }
}

/// GET /api/v1/teacher/question-banks/template.xlsx
pub async fn download_question_bank_template() -> Response {
    match build_question_bank_template_xlsx() {
        Ok(bytes) => (
            StatusCode::OK,
            [
                (
                    header::CONTENT_TYPE,
                    "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
                ),
                (
                    header::CONTENT_DISPOSITION,
                    "attachment; filename=\"question_bank_template.xlsx\"",
                ),
            ],
            bytes,
        )
            .into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "status": "ERROR", "message": e })),
        )
            .into_response(),
    }
}

/// POST /api/v1/teacher/question-banks/:id/import.xlsx
pub async fn import_bank_questions_xlsx(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(bank_id): Path<Uuid>,
    mut multipart: Multipart,
) -> Response {
    let auth = match authenticate_key(
        state.db.pool(),
        &headers,
        "/api/v1/teacher/question-banks/import",
        "teacher:question_bank:write",
    )
    .await
    {
        Ok(a) => a,
        Err(e) => return err_resp(e),
    };
    let exists: Option<Uuid> = sqlx::query_scalar(
        "SELECT id FROM question_banks WHERE id = $1 AND tenant_id = $2 AND teacher_id = $3",
    )
    .bind(bank_id)
    .bind(auth.tenant_id)
    .bind(&auth.owner_id)
    .fetch_optional(state.db.pool())
    .await
    .ok()
    .flatten();
    if exists.is_none() {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({ "status": "ERROR", "message": "Bank soal tidak ditemukan." })),
        )
            .into_response();
    }

    let mut file_bytes = Vec::new();
    while let Ok(Some(field)) = multipart.next_field().await {
        if let Ok(data) = field.bytes().await {
            file_bytes = data.to_vec();
            break;
        }
    }
    let rows = match parse_xlsx_generic_rows(&file_bytes) {
        Ok(r) => r,
        Err(e) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "status": "ERROR", "message": e })),
            )
                .into_response()
        }
    };

    let mut imported = 0usize;
    for r in rows {
        let get = |i: usize| r.get(i).map(|s| s.trim()).unwrap_or("");
        let text = get(0);
        if text.is_empty() {
            continue;
        }
        let qtype = match get(1).to_ascii_uppercase().as_str() {
            "SA" => "SA",
            "ESSAY" => "ESSAY",
            _ => "MC",
        };
        let opts = if qtype == "MC" {
            json!([
                { "key": "A", "label": get(2) },
                { "key": "B", "label": get(3) },
                { "key": "C", "label": get(4) },
                { "key": "D", "label": get(5) }
            ])
        } else {
            json!([])
        };
        let score: f32 = get(7).parse().unwrap_or(5.0);
        let _ = sqlx::query(
            "INSERT INTO bank_questions (bank_id, tenant_id, question_text, q_type, options_json, correct_answer, score, difficulty, explanation)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9)",
        )
        .bind(bank_id)
        .bind(auth.tenant_id)
        .bind(text)
        .bind(qtype)
        .bind(opts)
        .bind(get(6))
        .bind(score)
        .bind(if get(8).is_empty() { "medium" } else { get(8) })
        .bind(get(9))
        .execute(state.db.pool())
        .await;
        imported += 1;
    }

    (StatusCode::OK, Json(json!({ "imported": imported }))).into_response()
}

/// POST /api/v1/teacher/question-banks/:id/create-exam — enforces pool rule (SEC-53..55).
pub async fn create_exam_from_bank(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(bank_id): Path<Uuid>,
    Json(req): Json<CreateExamFromBankRequest>,
) -> Response {
    let auth = match authenticate_key(
        state.db.pool(),
        &headers,
        "/api/v1/teacher/question-banks/create-exam",
        "teacher:exam:write",
    )
    .await
    {
        Ok(a) => a,
        Err(e) => return err_resp(e),
    };

    let rows = sqlx::query(
        "SELECT id, question_text, q_type, options_json, correct_answer, score
         FROM bank_questions
         WHERE bank_id = $1 AND tenant_id = $2",
    )
    .bind(bank_id)
    .bind(auth.tenant_id)
    .fetch_all(state.db.pool())
    .await
    .unwrap_or_default();

    let warning = match evaluate_pool_rule(rows.len(), req.exam_question_count) {
        Ok(w) => w,
        Err(code) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({
                    "status": "ERROR",
                    "code": code,
                    "bank_count": rows.len(),
                    "exam_question_count": req.exam_question_count,
                    "message": "Jumlah soal di bank kurang dari jumlah soal ujian."
                })),
            )
                .into_response()
        }
    };

    let mut questions: Vec<ExamQuestion> = rows
        .into_iter()
        .take(req.exam_question_count)
        .map(|r| {
            let qtype_raw: String = r.get(2);
            let qtype = match qtype_raw.as_str() {
                "SA" => "short_answer",
                "ESSAY" => "essay",
                _ => "multiple_choice",
            };
            let opts: Vec<ExamOption> = serde_json::from_value(r.get(3)).unwrap_or_default();
            ExamQuestion {
                id: r.get::<Uuid, _>(0).to_string(),
                prompt: r.get(1),
                prompt_html: String::new(),
                image_b64: String::new(),
                math_latex: String::new(),
                question_type: qtype.to_string(),
                options: opts,
                correct_answer: Some(r.get(4)),
                rubric_keywords: vec![],
                max_score: r.get(5),
                allow_photo_answer: qtype == "essay",
                technical_terms: vec![],
            }
        })
        .collect();
    deterministic_shuffle(&mut questions, &format!("bank-exam|{bank_id}|{}", now_ms()));

    let exam_id = format!("EX-2026-{}", generate_random_hex(3).to_ascii_uppercase());
    let school_code = school_code_for_tenant_id(state.db.pool(), auth.tenant_id)
        .await
        .unwrap_or_else(|| "SCH-SMAN1".to_string());
    let q_json = serde_json::to_string(&questions).unwrap_or_else(|_| "[]".to_string());
    let lang = if req.language.trim().eq_ignore_ascii_case("en") {
        "en"
    } else {
        "id"
    };

    let _ = sqlx::query(
        "INSERT INTO exams (id, school_id, tenant_id, title, subject, duration_minutes, is_active, created_by_user_id, scope, status, language, questions_json, created_at_ms)
         VALUES ($1,$2,$3,$4,'', $5, TRUE, $6, 'SCHOOL', 'published', $7, $8, $9)",
    )
    .bind(&exam_id)
    .bind(&school_code)
    .bind(auth.tenant_id)
    .bind(req.title.trim())
    .bind(req.duration_minutes.max(5))
    .bind(&auth.owner_id)
    .bind(lang)
    .bind(q_json)
    .bind(now_ms())
    .execute(state.db.pool())
    .await;

    (
        StatusCode::OK,
        Json(json!({
            "exam_id": exam_id,
            "question_count": questions.len(),
            "language": lang,
            "warning": warning
        })),
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sec53_sec54_sec55_pool_rule() {
        assert_eq!(evaluate_pool_rule(9, 10), Err("INSUFFICIENT_POOL"));
        assert!(evaluate_pool_rule(10, 10).unwrap().is_some());
        assert!(evaluate_pool_rule(14, 10).unwrap().is_some());
        assert_eq!(evaluate_pool_rule(15, 10), Ok(None));
    }

    #[test]
    fn sec56_student_level_scramble_unique_per_session() {
        let qs: Vec<ExamQuestion> = (1..=10)
            .map(|i| ExamQuestion {
                id: format!("q{i}"),
                prompt: format!("P{i}"),
                prompt_html: String::new(),
                image_b64: String::new(),
                math_latex: String::new(),
                question_type: "multiple_choice".into(),
                options: vec![
                    ExamOption {
                        key: "A".into(),
                        label: "1".into(),
                        label_html: "".into(),
                        image_b64: "".into(),
                        math_latex: "".into(),
                    },
                    ExamOption {
                        key: "B".into(),
                        label: "2".into(),
                        label_html: "".into(),
                        image_b64: "".into(),
                        math_latex: "".into(),
                    },
                    ExamOption {
                        key: "C".into(),
                        label: "3".into(),
                        label_html: "".into(),
                        image_b64: "".into(),
                        math_latex: "".into(),
                    },
                    ExamOption {
                        key: "D".into(),
                        label: "4".into(),
                        label_html: "".into(),
                        image_b64: "".into(),
                        math_latex: "".into(),
                    },
                ],
                correct_answer: Some("A".into()),
                rubric_keywords: vec![],
                max_score: 10.0,
                allow_photo_answer: false,
                technical_terms: vec![],
            })
            .collect();

        let (q_a, opt_a) = compute_session_scramble("s-1", "stu-1", "ex-1", &qs);
        let (q_b, opt_b) = compute_session_scramble("s-2", "stu-2", "ex-1", &qs);
        assert_ne!(q_a, q_b);
        assert_ne!(opt_a["q1"], opt_b["q1"]);
        // Deterministic for same session
        let (q_a2, _) = compute_session_scramble("s-1", "stu-1", "ex-1", &qs);
        assert_eq!(q_a, q_a2);
    }
}
