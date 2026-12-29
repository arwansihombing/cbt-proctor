use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct School {
    pub id: String,
    pub name: String,
    pub domain: String,
    pub api_key: String,
    pub supervisor_token: String,
    pub supervisor_token_hash: String,
    pub strict_face_match: bool,
    pub local_face_key_mode: String, // "SERVER_MASTER" | "DEVICE_FALLBACK"
    pub lms_schedule_api_key: String,
    pub lms_webhook_url: String,
    pub lms_webhook_api_key: String,
    pub created_at_ms: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UserPublic {
    pub id: String,
    pub school_id: String,
    pub school_name: String,
    pub user_code: String, // NIS / NIP
    pub full_name: String,
    pub email: String,
    pub phone: String,
    pub role: String, // SISWA | GURU | PENGAWAS | ADMIN
    pub class_name: String,
    pub subject_specialty: String,
    pub teacher_api_key: String,
    pub lms_question_bank_url: String,
    pub lms_api_key: String,
    pub status: String, // ACTIVE | SUSPENDED
    pub face_image_b64: String,
    pub has_face_embedding: bool,
    pub embedding_dim: usize,
    pub face_enrolled_at_ms: Option<i64>,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
}

#[derive(Debug, Clone)]
pub struct UserWithEmbedding {
    pub user: UserPublic,
    pub face_embedding: Option<Vec<f32>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExamOption {
    pub key: String,
    pub label: String,
    #[serde(default)]
    pub label_html: String,
    #[serde(default)]
    pub image_b64: String,
    #[serde(default)]
    pub math_latex: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TechnicalTerm {
    pub term_en: String,
    pub term_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExamQuestion {
    pub id: String,
    pub prompt: String,
    #[serde(default)]
    pub prompt_html: String,
    #[serde(default)]
    pub image_b64: String,
    #[serde(default)]
    pub math_latex: String,
    #[serde(default = "default_question_type")]
    pub question_type: String, // multiple_choice | short_answer | essay
    #[serde(default)]
    pub options: Vec<ExamOption>,
    #[serde(default)]
    pub correct_answer: Option<String>,
    #[serde(default)]
    pub rubric_keywords: Vec<String>,
    #[serde(default = "default_max_score")]
    pub max_score: f32,
    #[serde(default)]
    pub allow_photo_answer: bool,
    #[serde(default)]
    pub technical_terms: Vec<TechnicalTerm>,
}

fn default_question_type() -> String {
    "multiple_choice".to_string()
}

fn default_max_score() -> f32 {
    10.0
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExamQuestionSanitized {
    pub id: String,
    pub number: usize,
    pub prompt: String,
    pub prompt_html: String,
    pub image_b64: String,
    pub math_latex: String,
    pub question_type: String,
    pub options: Vec<ExamOption>,
    pub allow_photo_answer: bool,
    #[serde(default)]
    pub technical_terms: Vec<TechnicalTerm>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QuestionStub {
    pub number: usize,
    pub id: String,
    pub question_type: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExamManifest {
    pub exam_id: String,
    pub title: String,
    pub subject: String,
    pub duration_minutes: u32,
    pub total_questions: usize,
    pub chunk_size: usize,
    pub question_stubs: Vec<QuestionStub>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExamRecord {
    pub id: String,
    pub school_id: String,
    pub title: String,
    pub subject: String,
    pub duration_minutes: u32,
    pub is_active: bool,
    #[serde(default)]
    pub created_by_user_id: String,
    #[serde(default)]
    pub teacher_name: String,
    #[serde(default)]
    pub target_classes: String,
    #[serde(default)]
    pub room_name: String,
    #[serde(default)]
    pub scheduled_start_iso: String,
    #[serde(default)]
    pub scheduled_end_iso: String,
    pub questions: Vec<ExamQuestion>,
    pub created_at_ms: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LmsScheduleItem {
    pub exam_id: String,
    pub title: String,
    pub subject: String,
    pub teacher_name: String,
    pub target_classes: String,
    pub room_name: String,
    pub scheduled_start_iso: String,
    pub scheduled_end_iso: String,
    pub duration_minutes: u32,
    pub total_questions: usize,
    pub is_active: bool,
    pub exambrowser_url: String,
    pub apk_link_url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionRecord {
    pub session_token: String,
    pub school_id: String,
    pub student_id: String,
    pub student_name: String,
    pub mode: String,
    pub exam_id: Option<String>,
    pub device_model: String,
    pub lock_status: String,
    pub violation_count: u32,
    pub face_similarity: Option<f32>,
    pub score: Option<f32>,
    pub answered_count: usize,
    pub last_seen_ms: i64,
    pub created_at_ms: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AlertRecord {
    pub id: i64,
    pub session_token: String,
    pub school_id: String,
    pub student_id: String,
    pub local_id: i64,
    pub timestamp_ms: i64,
    pub event_type: String,
    pub severity: String,
    pub payload_json: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SubmissionRecord {
    pub id: i64,
    pub exam_id: String,
    pub student_id: String,
    pub student_name: String,
    pub score: f32,
    pub correct_count: u32,
    pub total_mcq: u32,
    pub answered_count: usize,
    pub source: String,
    pub submitted_at_ms: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OcrResult {
    pub ocr_text: String,
    pub latex_formulas: Vec<String>,
    pub music_notation: String,
    pub detected_symbols: Vec<String>,
    pub confidence: f32,
    pub engine: String,
    pub note: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EssayGradeResult {
    pub score_0_to_100: f32,
    pub weighted_score: f32,
    pub max_score: f32,
    pub probability_correct: f32,
    pub verdict: String,
    pub core_points_matched: Vec<String>,
    pub core_points_missing: Vec<String>,
    pub expected_summary: String,
    pub feedback_id: String,
    pub engine: String,
    #[serde(default = "default_grading_source")]
    pub grading_source: String, // "gemini" | "local_fallback"
}

fn default_grading_source() -> String {
    "local_fallback".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EssayAnswerDetail {
    pub exam_id: String,
    pub student_id: String,
    pub student_name: String,
    pub question_id: String,
    pub question_type: String,
    pub question_prompt: String,
    pub expected_answer: String,
    pub rubric_keywords: Vec<String>,
    pub max_score: f32,
    pub answer_value: String,
    pub answer_image_b64: String,
    pub ocr_text: String,
    pub ai_score: Option<f32>,
    pub ai_grade: Option<EssayGradeResult>,
    pub updated_at_ms: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ViolationStat {
    pub event_type: String,
    pub label_id: String,
    pub count: usize,
    pub percentage: f32,
    pub affected_students: usize,
    pub severity: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OffenderStat {
    pub student_id: String,
    pub student_name: String,
    pub total_violations: usize,
    pub dominant_event: String,
    pub lock_status: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HardQuestionStat {
    pub exam_id: String,
    pub question_id: String,
    pub prompt_preview: String,
    pub total_attempts: usize,
    pub wrong_count: usize,
    pub wrong_rate_pct: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ViolationAnalytics {
    pub total_alerts: usize,
    pub critical_count: usize,
    pub warn_count: usize,
    pub info_count: usize,
    pub by_event_type: Vec<ViolationStat>,
    pub top_offenders: Vec<OffenderStat>,
    pub hardest_questions: Vec<HardQuestionStat>,
}

// ---------- Request DTOs ----------

#[derive(Debug, Deserialize)]
pub struct ChunkQuery {
    pub start: Option<usize>,
    pub limit: Option<usize>,
}

#[derive(Debug, Deserialize)]
pub struct VerifyFaceRequest {
    pub student_id: String,
    pub mode: String,
    #[serde(default)]
    pub api_key: String,
    #[serde(default)]
    pub exam_url: String,
    #[serde(default)]
    pub device_model: String,
    #[serde(default)]
    pub frames_jpeg_base64: Vec<String>,
}

#[derive(Debug, Deserialize)]
pub struct SyncAlertsRequest {
    pub student_id: String,
    pub alerts: Vec<IncomingAlert>,
}

#[derive(Debug, Deserialize)]
pub struct IncomingAlert {
    pub local_id: i64,
    pub timestamp_ms: i64,
    pub event_type: String,
    pub severity: String,
    #[serde(default)]
    pub payload: serde_json::Value,
}

#[derive(Debug, Deserialize)]
pub struct SyncAnswersRequest {
    pub exam_id: String,
    pub student_id: String,
    pub answers: Vec<IncomingAnswer>,
}

#[derive(Debug, Deserialize)]
pub struct IncomingAnswer {
    pub question_id: String,
    pub answer_value: String,
    #[serde(default)]
    pub updated_at_ms: i64,
    #[serde(default)]
    pub answer_image_b64: Option<String>,
    #[serde(default)]
    pub ocr_text: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct SupervisorUnlockRequest {
    pub student_id: String,
    pub supervisor_token: String,
}

#[derive(Debug, Deserialize)]
pub struct CreateSchoolRequest {
    pub name: String,
    pub domain: String,
    #[serde(default)]
    pub strict_face_match: bool,
    #[serde(default = "default_face_mode")]
    pub local_face_key_mode: String,
}

fn default_face_mode() -> String {
    "SERVER_MASTER".to_string()
}

#[derive(Debug, Deserialize)]
pub struct UpdateSchoolRequest {
    pub strict_face_match: Option<bool>,
    pub local_face_key_mode: Option<String>,
    pub name: Option<String>,
    pub domain: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct UpsertUserRequest {
    pub school_id: String,
    pub user_code: String,
    pub full_name: String,
    #[serde(default)]
    pub email: String,
    #[serde(default)]
    pub phone: String,
    #[serde(default = "default_role")]
    pub role: String,
    #[serde(default)]
    pub class_name: String,
    #[serde(default)]
    pub subject_specialty: String,
    #[serde(default)]
    pub lms_question_bank_url: String,
    #[serde(default)]
    pub lms_api_key: String,
    #[serde(default = "default_status")]
    pub status: String,
    #[serde(default)]
    pub face_image_b64: Option<String>,
}

fn default_role() -> String {
    "SISWA".to_string()
}

fn default_status() -> String {
    "ACTIVE".to_string()
}

#[derive(Debug, Deserialize)]
pub struct FaceTestRequest {
    pub image_b64: String,
    #[serde(default = "default_threshold")]
    pub threshold: f32,
}

fn default_threshold() -> f32 {
    0.72
}

#[derive(Debug, Deserialize)]
pub struct CreateExamRequest {
    pub id: Option<String>,
    pub school_id: String,
    pub title: String,
    #[serde(default)]
    pub subject: String,
    #[serde(default = "default_duration")]
    pub duration_minutes: u32,
    #[serde(default)]
    pub created_by_user_id: String,
    #[serde(default)]
    pub teacher_name: String,
    #[serde(default)]
    pub target_classes: String,
    #[serde(default)]
    pub room_name: String,
    #[serde(default)]
    pub scheduled_start_iso: String,
    #[serde(default)]
    pub scheduled_end_iso: String,
    pub questions: Vec<ExamQuestion>,
}

#[derive(Debug, Deserialize)]
pub struct TeacherPullLmsRequest {
    #[serde(default)]
    pub teacher_id: Option<String>,
    #[serde(default)]
    pub lms_url: Option<String>,
    #[serde(default)]
    pub lms_api_key: Option<String>,
    #[serde(default)]
    pub demo_fallback: Option<bool>,
}

#[derive(Debug, Deserialize)]
pub struct UpdateSchoolLmsRequest {
    #[serde(default)]
    pub lms_webhook_url: String,
    #[serde(default)]
    pub lms_webhook_api_key: String,
}

fn default_duration() -> u32 {
    90
}

#[derive(Debug, Deserialize)]
pub struct PublicSubmitRequest {
    pub student_id: String,
    #[serde(default)]
    pub student_name: String,
    pub answers: Vec<IncomingAnswer>,
}

#[derive(Debug, Deserialize)]
pub struct GenerateQuestionsRequest {
    pub topic: String,
    #[serde(default = "default_level")]
    pub level: String,
    #[serde(default = "default_count")]
    pub count: usize,
}

fn default_level() -> String {
    "SMA Kelas XI".to_string()
}

fn default_count() -> usize {
    5
}

#[derive(Debug, Deserialize)]
pub struct OcrRequest {
    pub image_b64: String,
    #[serde(default)]
    pub subject_hint: String,
    #[serde(default)]
    pub question_prompt: String,
}

#[derive(Debug, Deserialize)]
pub struct GradeEssayRequest {
    pub exam_id: String,
    pub student_id: String,
    pub question_id: String,
    #[serde(default)]
    pub student_text: Option<String>,
    #[serde(default)]
    pub ocr_text: Option<String>,
    #[serde(default)]
    pub answer_image_b64: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct GeminiSettingsRequest {
    pub api_key: String,
}
