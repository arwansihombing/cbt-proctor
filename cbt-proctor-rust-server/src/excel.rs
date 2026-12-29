use crate::auth::{authenticate_key, hash_api_key, school_code_for_tenant_id};
use crate::crypto::generate_random_hex;
use crate::db::now_ms;
use crate::routes::AppState;
use axum::{
    extract::{Multipart, Query, State},
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use calamine::{open_workbook_from_rs, Data, Reader, Xlsx};
use rust_xlsxwriter::Workbook;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::Row;
use std::collections::HashMap;
use std::io::Cursor;
use std::sync::Arc;
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UserImportRow {
    pub username: String,
    pub email: String,
    pub display_name: String,
    pub role: String,
    pub class_name: String,
    pub nisn: String,
    pub nip: String,
    pub nik: String,
}

/// SEC-40: Strict role creation policy (SUPER_ADMIN -> SCHOOL_ADMIN; SCHOOL_ADMIN -> TEACHER/PROCTOR/STUDENT).
pub fn can_creator_create_role(creator_type: &str, target_role: &str) -> bool {
    let target = target_role.trim().to_ascii_uppercase();
    match creator_type {
        "dinas" | "SUPER_ADMIN" => matches!(target.as_str(), "SCHOOL_ADMIN" | "ADMIN"),
        "school" | "SCHOOL_ADMIN" => matches!(
            target.as_str(),
            "TEACHER" | "GURU" | "PROCTOR" | "PENGAWAS" | "STUDENT" | "SISWA"
        ),
        _ => false,
    }
}

fn cell_to_string(c: &Data) -> String {
    match c {
        Data::String(s) => s.trim().to_string(),
        Data::Float(f) => {
            if f.fract() == 0.0 {
                format!("{:.0}", f)
            } else {
                f.to_string()
            }
        }
        Data::Int(i) => i.to_string(),
        Data::Bool(b) => b.to_string(),
        _ => String::new(),
    }
}

pub fn parse_user_rows_from_csv(bytes: &[u8]) -> Result<Vec<UserImportRow>, String> {
    let mut rdr = csv::ReaderBuilder::new()
        .flexible(true)
        .from_reader(Cursor::new(bytes));
    let mut out = Vec::new();
    for result in rdr.records() {
        let rec = result.map_err(|e| format!("CSV parse error: {e}"))?;
        let get = |i: usize| rec.get(i).unwrap_or("").trim().to_string();
        if get(0).is_empty() && get(2).is_empty() {
            continue;
        }
        out.push(UserImportRow {
            username: get(0),
            email: get(1),
            display_name: get(2),
            role: get(3),
            class_name: get(4),
            nisn: get(5),
            nip: get(6),
            nik: get(7),
        });
    }
    Ok(out)
}

pub fn parse_user_rows_from_xlsx(bytes: &[u8]) -> Result<Vec<UserImportRow>, String> {
    let cursor = Cursor::new(bytes.to_vec());
    let mut wb: Xlsx<_> = open_workbook_from_rs(cursor).map_err(|e| format!("XLSX error: {e}"))?;
    let range = wb
        .worksheet_range_at(0)
        .ok_or_else(|| "Workbook kosong".to_string())?
        .map_err(|e| format!("Sheet error: {e}"))?;
    let mut out = Vec::new();
    for (idx, row) in range.rows().enumerate() {
        if idx == 0 {
            continue; // skip header
        }
        let get = |i: usize| row.get(i).map(cell_to_string).unwrap_or_default();
        if get(0).is_empty() && get(2).is_empty() {
            continue;
        }
        out.push(UserImportRow {
            username: get(0),
            email: get(1),
            display_name: get(2),
            role: get(3),
            class_name: get(4),
            nisn: get(5),
            nip: get(6),
            nik: get(7),
        });
    }
    Ok(out)
}

pub fn build_users_template_xlsx() -> Result<Vec<u8>, String> {
    let mut wb = Workbook::new();
    let sheet = wb.add_worksheet();
    let headers = [
        "username",
        "email",
        "display_name",
        "role",
        "class",
        "nisn",
        "nip",
        "nik",
    ];
    for (c, h) in headers.iter().enumerate() {
        sheet
            .write_string(0, c as u16, *h)
            .map_err(|e| e.to_string())?;
    }
    let examples = [
        [
            "budi.x1",
            "budi@sman1.sch.id",
            "Budi Santoso",
            "STUDENT",
            "X-1",
            "0081234567",
            "",
            "3201010101080001",
        ],
        [
            "guru.mtk",
            "guru@sman1.sch.id",
            "Dra. Sari Indah",
            "TEACHER",
            "Guru Mapel",
            "",
            "198001012005012001",
            "3201010101800002",
        ],
    ];
    for (r, row) in examples.iter().enumerate() {
        for (c, val) in row.iter().enumerate() {
            sheet
                .write_string((r + 1) as u32, c as u16, *val)
                .map_err(|e| e.to_string())?;
        }
    }
    wb.save_to_buffer().map_err(|e| e.to_string())
}

pub fn build_passwords_xlsx(rows: &[(String, String, String, String)]) -> Result<Vec<u8>, String> {
    let mut wb = Workbook::new();
    let sheet = wb.add_worksheet();
    let headers = ["username", "display_name", "role", "initial_password"];
    for (c, h) in headers.iter().enumerate() {
        sheet
            .write_string(0, c as u16, *h)
            .map_err(|e| e.to_string())?;
    }
    for (r, (u, d, role, pw)) in rows.iter().enumerate() {
        let row_idx = (r + 1) as u32;
        sheet
            .write_string(row_idx, 0, u)
            .map_err(|e| e.to_string())?;
        sheet
            .write_string(row_idx, 1, d)
            .map_err(|e| e.to_string())?;
        sheet
            .write_string(row_idx, 2, role)
            .map_err(|e| e.to_string())?;
        sheet
            .write_string(row_idx, 3, pw)
            .map_err(|e| e.to_string())?;
    }
    wb.save_to_buffer().map_err(|e| e.to_string())
}

#[allow(dead_code)]
pub fn build_question_bank_template_xlsx() -> Result<Vec<u8>, String> {
    let mut wb = Workbook::new();
    let sheet = wb.add_worksheet();
    let headers = [
        "question_text",
        "type",
        "option_a",
        "option_b",
        "option_c",
        "option_d",
        "correct_answer",
        "score",
        "difficulty",
        "explanation",
    ];
    for (c, h) in headers.iter().enumerate() {
        sheet
            .write_string(0, c as u16, *h)
            .map_err(|e| e.to_string())?;
    }
    let sample = [
        "Berapa hasil 2 + 2?",
        "MC",
        "3",
        "4",
        "5",
        "6",
        "B",
        "5",
        "easy",
        "Penjumlahan dasar",
    ];
    for (c, val) in sample.iter().enumerate() {
        sheet
            .write_string(1, c as u16, *val)
            .map_err(|e| e.to_string())?;
    }
    wb.save_to_buffer().map_err(|e| e.to_string())
}

#[allow(dead_code)]
pub fn parse_xlsx_generic_rows(bytes: &[u8]) -> Result<Vec<Vec<String>>, String> {
    let cursor = Cursor::new(bytes.to_vec());
    let mut wb: Xlsx<_> = open_workbook_from_rs(cursor).map_err(|e| format!("XLSX error: {e}"))?;
    let range = wb
        .worksheet_range_at(0)
        .ok_or_else(|| "Workbook kosong".to_string())?
        .map_err(|e| format!("Sheet error: {e}"))?;
    let mut out = Vec::new();
    for (idx, row) in range.rows().enumerate() {
        if idx == 0 {
            continue;
        }
        out.push(row.iter().map(cell_to_string).collect());
    }
    Ok(out)
}

/// GET /api/v1/users?created_by_me=true
pub async fn list_users_v2(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let auth = match authenticate_key(state.db.pool(), &headers, "/api/v1/users", "admin:*").await {
        Ok(a) => a,
        Err(e) => {
            return (
                e.0,
                Json(json!({ "status": "ERROR", "code": e.1, "message": e.2 })),
            )
                .into_response()
        }
    };
    let created_by_me = query
        .get("created_by_me")
        .map(|v| v == "true")
        .unwrap_or(false);
    let rows = if created_by_me {
        sqlx::query(
            "SELECT id, username, display_name, role, nisn, nip, nik, class_name, tenant_id, created_by, password_exported_at
             FROM users WHERE tenant_id = $1 AND created_by = $2 ORDER BY created_at_ms DESC",
        )
        .bind(auth.tenant_id)
        .bind(auth.key_id)
        .fetch_all(state.db.pool())
        .await
    } else if auth.owner_type == "dinas" {
        sqlx::query(
            "SELECT id, username, display_name, role, nisn, nip, nik, class_name, tenant_id, created_by, password_exported_at
             FROM users ORDER BY created_at_ms DESC",
        )
        .fetch_all(state.db.pool())
        .await
    } else {
        sqlx::query(
            "SELECT id, username, display_name, role, nisn, nip, nik, class_name, tenant_id, created_by, password_exported_at
             FROM users WHERE tenant_id = $1 ORDER BY created_at_ms DESC",
        )
        .bind(auth.tenant_id)
        .fetch_all(state.db.pool())
        .await
    };

    let users: Vec<_> = rows
        .unwrap_or_default()
        .into_iter()
        .map(|r| {
            json!({
                "id": r.get::<String, _>(0),
                "username": r.get::<String, _>(1),
                "display_name": r.get::<String, _>(2),
                "role": r.get::<String, _>(3),
                "nisn": r.get::<String, _>(4),
                "nip": r.get::<String, _>(5),
                "nik": r.get::<String, _>(6),
                "class_name": r.get::<String, _>(7),
                "tenant_id": r.get::<Uuid, _>(8),
                "created_by": r.get::<Option<Uuid>, _>(9),
                "password_exported_at": r.get::<Option<chrono::DateTime<chrono::Utc>>, _>(10),
            })
        })
        .collect();
    (StatusCode::OK, Json(json!({ "users": users }))).into_response()
}

/// POST /api/v1/users/import (multipart CSV/XLSX)
pub async fn import_users_endpoint(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    mut multipart: Multipart,
) -> Response {
    let auth = match authenticate_key(state.db.pool(), &headers, "/api/v1/users/import", "admin:*")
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

    let mut filename = String::new();
    let mut file_bytes = Vec::new();
    while let Ok(Some(field)) = multipart.next_field().await {
        if let Some(name) = field.file_name() {
            filename = name.to_ascii_lowercase();
        }
        if let Ok(data) = field.bytes().await {
            file_bytes = data.to_vec();
            break;
        }
    }
    if file_bytes.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "status": "ERROR", "message": "File CSV/XLSX wajib diunggah." })),
        )
            .into_response();
    }

    let rows = if filename.ends_with(".xlsx") {
        parse_user_rows_from_xlsx(&file_bytes)
    } else {
        parse_user_rows_from_csv(&file_bytes)
    };
    let rows = match rows {
        Ok(r) => r,
        Err(e) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "status": "ERROR", "message": e })),
            )
                .into_response()
        }
    };

    let school_code = school_code_for_tenant_id(state.db.pool(), auth.tenant_id)
        .await
        .unwrap_or_else(|| "SCH-SMAN1".to_string());
    let now = now_ms();
    let mut created = 0usize;
    let mut skipped = 0usize;
    let mut errors = Vec::new();

    for (idx, row) in rows.into_iter().enumerate() {
        if !can_creator_create_role(&auth.owner_type, &row.role) {
            skipped += 1;
            errors.push(format!(
                "Baris {}: role '{}' tidak diizinkan (SEC-40)",
                idx + 2,
                row.role
            ));
            continue;
        }
        let user_code = if !row.nisn.is_empty() {
            row.nisn.clone()
        } else if !row.nip.is_empty() {
            row.nip.clone()
        } else {
            row.username.clone()
        };
        if user_code.is_empty() {
            skipped += 1;
            errors.push(format!("Baris {}: username/NISN/NIP kosong", idx + 2));
            continue;
        }
        let id = format!("USR-{}", generate_random_hex(4).to_ascii_uppercase());
        let res = sqlx::query(
            "INSERT INTO users (id, school_id, tenant_id, user_code, username, full_name, display_name, email, role, class_name, nisn, nip, nik, created_by, status, created_at_ms, updated_at_ms)
             VALUES ($1,$2,$3,$4,$5,$6,$6,$7,$8,$9,$10,$11,$12,$13,'ACTIVE',$14,$14)",
        )
        .bind(&id)
        .bind(&school_code)
        .bind(auth.tenant_id)
        .bind(&user_code)
        .bind(&row.username)
        .bind(&row.display_name)
        .bind(&row.email)
        .bind(row.role.to_ascii_uppercase())
        .bind(&row.class_name)
        .bind(&row.nisn)
        .bind(&row.nip)
        .bind(&row.nik)
        .bind(auth.key_id)
        .bind(now)
        .execute(state.db.pool())
        .await;
        match res {
            Ok(_) => created += 1,
            Err(e) => {
                skipped += 1;
                errors.push(format!(
                    "Baris {} ({}): duplikat/gagal ({e})",
                    idx + 2,
                    user_code
                ));
            }
        }
    }

    (
        StatusCode::OK,
        Json(json!({ "created": created, "skipped": skipped, "errors": errors })),
    )
        .into_response()
}

/// GET /api/v1/users/import/template.xlsx
pub async fn download_users_template() -> Response {
    match build_users_template_xlsx() {
        Ok(bytes) => (
            StatusCode::OK,
            [
                (
                    header::CONTENT_TYPE,
                    "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
                ),
                (
                    header::CONTENT_DISPOSITION,
                    "attachment; filename=\"users_import_template.xlsx\"",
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

/// GET /api/v1/users/export-passwords.xlsx — One-time password export (argon2id hashed on save).
pub async fn export_passwords_once(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Response {
    let auth = match authenticate_key(
        state.db.pool(),
        &headers,
        "/api/v1/users/export-passwords.xlsx",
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

    let rows = sqlx::query(
        "SELECT id, username, display_name, role
         FROM users
         WHERE tenant_id = $1 AND created_by = $2 AND password_exported_at IS NULL",
    )
    .bind(auth.tenant_id)
    .bind(auth.key_id)
    .fetch_all(state.db.pool())
    .await
    .unwrap_or_default();

    if rows.is_empty() {
        return (
            StatusCode::CONFLICT,
            Json(json!({ "status": "ERROR", "code": "ALREADY_EXPORTED", "message": "Password awal sudah pernah diexport atau belum ada user baru." })),
        )
            .into_response();
    }

    let mut export_rows = Vec::with_capacity(rows.len());
    for r in rows {
        let uid: String = r.get(0);
        let uname: String = r.get(1);
        let dname: String = r.get(2);
        let role: String = r.get(3);
        let initial_pw = generate_random_hex(6);
        let hash = match hash_api_key(&initial_pw) {
            Ok(h) => h,
            Err(e) => {
                return (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(json!({ "status": "ERROR", "message": e })),
                )
                    .into_response()
            }
        };
        let _ = sqlx::query(
            "UPDATE users SET initial_password_hash = $1, password_exported_at = NOW(), must_change_password = TRUE WHERE id = $2",
        )
        .bind(hash)
        .bind(&uid)
        .execute(state.db.pool())
        .await;
        export_rows.push((uname, dname, role, initial_pw));
    }

    match build_passwords_xlsx(&export_rows) {
        Ok(bytes) => (
            StatusCode::OK,
            [
                (
                    header::CONTENT_TYPE,
                    "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
                ),
                (
                    header::CONTENT_DISPOSITION,
                    "attachment; filename=\"initial_passwords_onetime.xlsx\"",
                ),
                (header::CACHE_CONTROL, "no-store"),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sec40_role_creation_policy() {
        assert!(can_creator_create_role("dinas", "SCHOOL_ADMIN"));
        assert!(can_creator_create_role("school", "STUDENT"));
        assert!(can_creator_create_role("school", "TEACHER"));
        assert!(!can_creator_create_role("school", "SCHOOL_ADMIN"));
        assert!(!can_creator_create_role("school", "SUPER_ADMIN"));
        assert!(!can_creator_create_role("teacher", "STUDENT"));
    }

    #[test]
    fn xlsx_template_and_roundtrip() {
        let bytes = build_users_template_xlsx().unwrap();
        assert!(!bytes.is_empty());
        let rows = parse_user_rows_from_xlsx(&bytes).unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].username, "budi.x1");
        assert_eq!(rows[0].nisn, "0081234567");
    }
}
