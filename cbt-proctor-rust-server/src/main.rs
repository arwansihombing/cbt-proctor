mod ai;
mod ai_providers;
mod auth;
mod backup;
mod branding;
mod crypto;
mod db;
mod deeplink;
mod dinas;
mod domain;
mod excel;
mod face;
mod face_sync;
mod i18n;
mod jwt;
mod lms;
mod lms_sync;
mod models;
mod pool;
mod rls;
mod routes;
mod ssrf;

use axum::{
    extract::DefaultBodyLimit,
    routing::{delete, get, patch, post, put},
    Router,
};
use db::ServerDb;
use routes::AppState;
use std::net::SocketAddr;
use std::sync::Arc;
use tokio::sync::broadcast;
use tower_http::cors::{Any, CorsLayer};

#[tokio::main]
async fn main() {
    let database_url = std::env::var("DATABASE_URL")
        .unwrap_or_else(|_| "postgres://postgres:test@localhost:5432/cbt".to_string());
    let port: u16 = std::env::var("PORT")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(8080);
    let env_gemini_api_key = std::env::var("GEMINI_API_KEY").ok();

    let db = ServerDb::connect(&database_url)
        .await
        .expect("Failed to initialize PostgreSQL database");
    let (tx, _rx) = broadcast::channel::<String>(128);

    let state = Arc::new(AppState {
        db,
        tx,
        env_gemini_api_key,
    });

    let cors = CorsLayer::new()
        .allow_origin(Any)
        .allow_methods(Any)
        .allow_headers(Any);

    let app = Router::new()
        // Static RWD Web App, Portal Guru (/guru) & ExamBrowser PC Route (/ujian)
        .route("/", get(routes::serve_index))
        .route("/guru", get(routes::serve_index))
        .route("/ujian", get(routes::serve_index))
        .route("/ujian/:exam_id", get(routes::serve_index))
        .route("/exam/:exam_id", get(routes::serve_index))
        .route("/brand/dinas.svg", get(branding::serve_dinas_svg))
        .route("/brand/tenant/logo.svg", get(branding::serve_tenant_svg))
        .route("/styles.css", get(routes::serve_styles))
        .route("/app.js", get(routes::serve_js))
        // Health & Auth
        .route("/api/v1/health", get(routes::health_check))
        .route("/api/v1/i18n/:lang", get(i18n::get_i18n))
        .route("/api/v1/auth/login", post(jwt::auth_login))
        // APK Proktor Contract APIs (incl. 5-question chunking!)
        .route("/api/v1/proctor/verify-face", post(routes::verify_face))
        .route(
            "/api/v1/exam/session/start",
            post(routes::start_exam_session_v2),
        )
        .route("/api/v1/exam/manifest", get(routes::get_exam_manifest))
        .route("/api/v1/exam/chunk", get(routes::get_encrypted_exam_chunk))
        .route(
            "/api/v1/exam/package",
            get(routes::get_encrypted_exam_package),
        )
        .route("/api/v1/proctor/alerts/sync", post(routes::sync_alerts))
        .route("/api/v1/exam/answers/sync", post(routes::sync_answers))
        .route(
            "/api/v1/admin/proctor/unlock/:session_id",
            post(routes::admin_unlock_session),
        )
        .route(
            "/api/v1/exam/session/:session_id/face",
            get(face_sync::get_session_face_metric),
        )
        .route(
            "/api/v1/admin/users/:id/face-metric",
            post(face_sync::store_user_face_metric),
        )
        .route(
            "/api/v1/exam/session/:session_id/lock-status",
            get(routes::get_session_lock_status),
        )
        .route(
            "/api/v1/proctor/supervisor-unlock",
            post(routes::supervisor_unlock),
        )
        // Public Web CBT & ExamBrowser (/ujian) APIs
        .route("/api/v1/cbt/public/:exam_id", get(routes::get_public_exam))
        .route(
            "/api/v1/cbt/public/:exam_id/manifest",
            get(routes::get_public_exam_manifest),
        )
        .route(
            "/api/v1/cbt/public/:exam_id/chunk",
            get(routes::get_public_exam_chunk),
        )
        .route(
            "/api/v1/cbt/public/:exam_id/submit",
            post(routes::submit_public_exam),
        )
        .route("/api/v1/cbt/ocr", post(routes::ocr_essay_photo))
        // Admin, Users (Face Image), Analytics, Essay AI Grader & Settings
        .route(
            "/.well-known/assetlinks.json",
            get(domain::serve_assetlinks),
        )
        .route("/api/v1/domain/allow", get(domain::caddy_allow_domain))
        .route("/api/v1/admin/domain", get(domain::get_admin_domain))
        .route(
            "/api/v1/admin/domain/custom",
            post(domain::set_custom_domain).delete(domain::delete_custom_domain),
        )
        .route("/api/v1/admin/bootstrap", get(routes::admin_bootstrap))
        .route(
            "/api/v1/admin/api-keys",
            get(routes::list_api_keys_endpoint).post(routes::create_api_key_endpoint),
        )
        .route(
            "/api/v1/admin/api-keys/:id/rotate",
            post(routes::rotate_api_key_endpoint),
        )
        .route(
            "/api/v1/admin/api-keys/:id/revoke",
            post(routes::revoke_api_key_endpoint),
        )
        .route(
            "/api/v1/dinas/exams",
            get(dinas::list_dinas_exams).post(dinas::create_dinas_exam),
        )
        .route("/api/v1/dinas/analytics", get(dinas::get_dinas_analytics))
        .route("/api/v1/admin/analytics", get(routes::get_analytics))
        .route(
            "/api/v1/admin/settings/gemini",
            post(routes::save_gemini_settings),
        )
        .route("/api/v1/admin/stream", get(routes::admin_stream))
        .route("/api/v1/admin/schools", post(routes::create_school))
        .route("/api/v1/admin/schools/:id", patch(routes::update_school))
        .route(
            "/api/v1/admin/schools/:id/rotate-key",
            post(routes::rotate_school_key),
        )
        .route(
            "/api/v1/admin/schools/:id/lms",
            patch(routes::update_school_lms),
        )
        .route(
            "/api/v1/admin/schools/:id/push-schedules-to-lms",
            post(routes::push_schedules_to_lms),
        )
        .route("/api/v1/users", get(excel::list_users_v2))
        .route("/api/v1/users/import", post(excel::import_users_endpoint))
        .route(
            "/api/v1/users/import/template.xlsx",
            get(excel::download_users_template),
        )
        .route(
            "/api/v1/users/export-passwords.xlsx",
            get(excel::export_passwords_once),
        )
        .route(
            "/api/v1/admin/users",
            get(routes::list_users).post(routes::create_user),
        )
        .route(
            "/api/v1/admin/users/:id",
            put(routes::update_user).delete(routes::delete_user),
        )
        .route(
            "/api/v1/admin/users/:id/rotate-teacher-key",
            post(routes::rotate_teacher_key),
        )
        .route(
            "/api/v1/admin/users/:id/verify-face-test",
            post(routes::verify_user_face_test),
        )
        // Per-Teacher API Key & LMS Bank Soal Pull + Inbound LMS Schedule API
        .route(
            "/api/v1/teacher/ai-keys",
            get(ai_providers::list_teacher_ai_keys).post(ai_providers::add_teacher_ai_key),
        )
        .route(
            "/api/v1/teacher/ai-keys/:id",
            delete(ai_providers::delete_teacher_ai_key),
        )
        .route(
            "/api/v1/teacher/ai-keys/:id/test",
            post(ai_providers::test_teacher_ai_key),
        )
        .route(
            "/api/v1/teacher/question-banks",
            get(pool::list_question_banks).post(pool::create_question_bank),
        )
        .route(
            "/api/v1/teacher/question-banks/template.xlsx",
            get(pool::download_question_bank_template),
        )
        .route(
            "/api/v1/teacher/question-banks/:id/import.xlsx",
            post(pool::import_bank_questions_xlsx),
        )
        .route(
            "/api/v1/teacher/question-banks/:id/create-exam",
            post(pool::create_exam_from_bank),
        )
        .route(
            "/api/v1/teacher/exams",
            get(routes::teacher_list_exams).post(routes::teacher_create_exam),
        )
        .route(
            "/api/v1/teacher/lms/pull-questions",
            post(routes::teacher_pull_lms_questions),
        )
        .route(
            "/api/v1/lms/deep-link/validate",
            post(deeplink::validate_deep_link_endpoint),
        )
        .route("/api/v1/lms/schedules", get(lms::get_lms_schedules_v2))
        .route(
            "/api/v1/admin/backup/config",
            put(backup::put_backup_config),
        )
        .route("/api/v1/admin/backup/run", post(backup::run_backup_now))
        .route(
            "/api/v1/admin/backup/restore/:backup_id",
            post(backup::restore_backup),
        )
        .route("/api/v1/admin/backup/list", get(backup::list_backups))
        .route("/api/v1/admin/sync/status", get(lms_sync::get_sync_status))
        .route(
            "/api/v1/admin/sync/settings",
            patch(lms_sync::update_sync_settings),
        )
        .route(
            "/api/v1/admin/schools/:id/lms/sync",
            post(lms_sync::sync_school_from_lms),
        )
        .route(
            "/api/v1/admin/schools/:id/import-students.xlsx",
            post(lms_sync::import_students_xlsx),
        )
        .route(
            "/api/v1/admin/schools/:id/import-students/template.xlsx",
            get(excel::download_users_template),
        )
        .route(
            "/api/v1/admin/schools/:id/lms-key",
            get(lms::get_school_lms_key),
        )
        .route(
            "/api/v1/admin/schools/:id/lms-key/rotate",
            post(lms::rotate_school_lms_key),
        )
        .route(
            "/api/v1/admin/schools/:id/lms-key/revoke",
            post(lms::revoke_school_lms_key),
        )
        .route("/api/v1/admin/exams", post(routes::create_exam))
        .route("/api/v1/admin/exams/:id", delete(routes::delete_exam))
        .route(
            "/api/v1/admin/exams/:id/rotate-dek",
            post(routes::rotate_exam_dek_endpoint),
        )
        .route(
            "/api/v1/admin/ai/generate-questions",
            post(routes::generate_questions_ai),
        )
        .route(
            "/api/v1/admin/ai/grade-essay",
            post(routes::grade_essay_endpoint),
        )
        // 15 MB limit for rich Word images + base64 face/essay photos
        .layer(axum::middleware::from_fn_with_state(
            state.clone(),
            domain::host_tenant_guard,
        ))
        .layer(DefaultBodyLimit::max(15 * 1024 * 1024))
        .layer(cors)
        .with_state(state);

    let addr = SocketAddr::from(([0, 0, 0, 0], port));
    println!("CBT Proktor Full-Stack Rust Server listening on http://{addr}");
    println!("PostgreSQL connected | ExamBrowser PC route: /ujian");

    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .expect("Failed to bind port");
    axum::serve(listener, app).await.expect("Server failed");
}
