use axum::{
    extract::Path,
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use serde_json::{json, Value};

/// Returns the UI translation dictionary for `id` or `en` (falls back to `id`).
pub fn ui_strings_for(lang: &str) -> (&'static str, Value) {
    match lang.trim().to_ascii_lowercase().as_str() {
        "en" => (
            "en",
            json!({
                "app_title": "CBT Proctor Suite",
                "nav_dashboard": "Dashboard",
                "nav_teacher": "Teacher Portal",
                "nav_admin": "Admin",
                "nav_proctor": "Proctor",
                "nav_exam": "Exam",
                "login_title": "Sign in to CBT Proctor",
                "login_nisn": "NISN / NIP / Username",
                "login_password": "Password",
                "login_submit": "Sign In",
                "exam_next": "Next Question",
                "exam_prev": "Previous",
                "exam_submit": "Submit Exam",
                "exam_timer": "Time Remaining",
                "exam_chunk_progress": "Loaded batch",
                "lockdown_title": "Exam Locked",
                "lockdown_unlock_admin": "Unlock Session",
                "pool_low_warning": "Low pool, high repetition risk",
                "technical_terms_label": "Technical Terms"
            }),
        ),
        _ => (
            "id",
            json!({
                "app_title": "CBT Proktor Virtual",
                "nav_dashboard": "Dasbor",
                "nav_teacher": "Portal Guru",
                "nav_admin": "Admin",
                "nav_proctor": "Proktor",
                "nav_exam": "Ujian",
                "login_title": "Masuk CBT Proktor",
                "login_nisn": "NISN / NIP / Username",
                "login_password": "Kata Sandi",
                "login_submit": "Masuk",
                "exam_next": "Soal Berikutnya",
                "exam_prev": "Sebelumnya",
                "exam_submit": "Selesai Ujian",
                "exam_timer": "Sisa Waktu",
                "exam_chunk_progress": "Paket dimuat",
                "lockdown_title": "Ujian Terkunci",
                "lockdown_unlock_admin": "Buka Kunci Sesi",
                "pool_low_warning": "Pool rendah, risiko pengulangan tinggi",
                "technical_terms_label": "Istilah Teknis"
            }),
        ),
    }
}

/// GET /api/v1/i18n/:lang
pub async fn get_i18n(Path(lang): Path<String>) -> Response {
    let (resolved, strings) = ui_strings_for(&lang);
    (
        StatusCode::OK,
        [("cache-control", "public, max-age=300")],
        Json(json!({ "lang": resolved, "strings": strings })),
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sec46_sec48_i18n_fallback_to_id() {
        let (lang_en, en) = ui_strings_for("en");
        assert_eq!(lang_en, "en");
        assert_eq!(en["exam_next"], "Next Question");

        let (lang_id, id) = ui_strings_for("fr");
        assert_eq!(lang_id, "id");
        assert_eq!(id["exam_next"], "Soal Berikutnya");
    }
}
