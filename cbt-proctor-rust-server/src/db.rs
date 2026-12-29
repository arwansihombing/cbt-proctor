use crate::crypto::{
    generate_api_key, generate_lms_schedule_key, generate_random_hex, generate_supervisor_token,
    generate_teacher_api_key, sha256_hex,
};
use crate::face::generate_demo_portrait;
use crate::models::{
    AlertRecord, EssayAnswerDetail, EssayGradeResult, ExamOption, ExamQuestion, ExamRecord,
    HardQuestionStat, IncomingAnswer, LmsScheduleItem, OffenderStat, School, SessionRecord,
    SubmissionRecord, UserPublic, UserWithEmbedding, ViolationAnalytics, ViolationStat,
};
use sqlx::{
    postgres::{PgPoolOptions, PgRow},
    PgPool, Row,
};
use std::collections::{HashMap, HashSet};
use std::time::{SystemTime, UNIX_EPOCH};

pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn event_label_id(event_type: &str) -> &'static str {
    match event_type {
        "NO_FACE_DETECTED" => "Wajah tidak terlihat di kamera depan",
        "MULTI_FACE_DETECTED" => "Terdeteksi lebih dari 1 wajah",
        "HEAD_TURN_EXCESSIVE" => "Kepala menoleh >25° terlalu lama",
        "FRONT_CAMERA_OBSTRUCTED" => "Kamera depan tertutup/gelap",
        "BACK_CAMERA_FACE_DETECTED" => "Orang lain terdeteksi di kamera belakang",
        "BACK_CAMERA_OBSTRUCTED" => "Kamera belakang tertutup/gelap",
        "SUSPICIOUS_AUDIO" => "Suara manusia mencurigakan (VAD)",
        "APP_BACKGROUNDED" => "Keluar / pindah aplikasi",
        "APP_STOPPED" => "Aplikasi ujian dihentikan/minimize",
        "WINDOW_FOCUS_LOST" => "Fokus layar hilang / keluar pinning",
        "MULTI_WINDOW_DETECTED" => "Mencoba split-screen / multi-window",
        "OVERLAY_DETECTED" => "Aplikasi mengambang (overlay) terdeteksi",
        "FACE_MISMATCH_IMPOSTOR" => "Wajah saat buka kunci tidak cocok (indikasi joki)",
        "DEVTOOLS_ATTEMPT" => "Upaya membuka Inspect/DevTools di PC",
        "COPY_PASTE_ATTEMPT" => "Upaya copy-paste saat ujian",
        "LOCKDOWN_UNLOCKED_2FA" => "Berhasil buka kunci 2FA biometrik",
        "LOCKDOWN_UNLOCKED_SUPERVISOR" => "Dibuka manual dengan token pengawas",
        _ => "Pelanggaran lain",
    }
}

#[derive(Clone)]
pub struct ServerDb {
    pool: PgPool,
}

impl ServerDb {
    pub async fn connect(database_url: &str) -> Result<Self, String> {
        let pool = PgPoolOptions::new()
            .max_connections(16)
            .connect(database_url)
            .await
            .map_err(|e| format!("postgres connect failed: {e}"))?;
        let db = Self { pool };
        db.run_migrations().await?;
        db.seed_if_empty().await?;
        Ok(db)
    }

    pub fn pool(&self) -> &PgPool {
        &self.pool
    }

    pub async fn run_migrations(&self) -> Result<(), String> {
        sqlx::migrate!("./migrations")
            .run(&self.pool)
            .await
            .map_err(|e| format!("migration failed: {e}"))
    }

    async fn seed_if_empty(&self) -> Result<(), String> {
        let mut conn = self
            .pool
            .acquire()
            .await
            .map_err(|e| format!("acquire conn failed: {e}"))?;
        sqlx::query("SELECT pg_advisory_lock(20260101)")
            .execute(&mut *conn)
            .await
            .map_err(|e| format!("advisory lock failed: {e}"))?;
        let res = self.seed_if_empty_inner().await;
        if res.is_ok() {
            let _ = crate::auth::seed_demo_api_keys(&self.pool).await;
        }
        let _ = sqlx::query("SELECT pg_advisory_unlock(20260101)")
            .execute(&mut *conn)
            .await;
        res
    }

    async fn seed_if_empty_inner(&self) -> Result<(), String> {
        let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM schools")
            .fetch_one(&self.pool)
            .await
            .map_err(|e| e.to_string())?;
        if count > 0 {
            return Ok(());
        }
        let now = now_ms();

        // Seed 2 schools (including LMS Schedule API Keys)
        let sch1_token = "PROCTOR-2026-99";
        sqlx::query(
            "INSERT INTO schools (id, tenant_id, name, domain, api_key, supervisor_token, supervisor_token_hash, strict_face_match, local_face_key_mode, lms_schedule_api_key, lms_webhook_url, lms_webhook_api_key, created_at_ms)
             VALUES ($1,'00000000-0000-4000-8000-000000000101'::uuid,$2,$3,$4,$5,$6,$7,$8,$9,'','',$10)",
        )
        .bind("SCH-SMAN1")
        .bind("SMA Negeri 1 Nusantara")
        .bind("ujian.sman1.sch.id")
        .bind("sch_live_sman1_demo_2026")
        .bind(sch1_token)
        .bind(sha256_hex(sch1_token))
        .bind(false)
        .bind("SERVER_MASTER")
        .bind("lms_sched_sman1_2026")
        .bind(now)
        .execute(&self.pool)
        .await
        .map_err(|e| e.to_string())?;

        let sch2_token = "PROCTOR-SMK-2026";
        sqlx::query(
            "INSERT INTO schools (id, tenant_id, name, domain, api_key, supervisor_token, supervisor_token_hash, strict_face_match, local_face_key_mode, lms_schedule_api_key, lms_webhook_url, lms_webhook_api_key, created_at_ms)
             VALUES ($1,'00000000-0000-4000-8000-000000000102'::uuid,$2,$3,$4,$5,$6,$7,$8,$9,'','',$10)",
        )
        .bind("SCH-SMKTEK")
        .bind("SMK Teknologi Mandiri")
        .bind("cbt.smktek.sch.id")
        .bind("sch_live_smktek_demo_2026")
        .bind(sch2_token)
        .bind(sha256_hex(sch2_token))
        .bind(false)
        .bind("DEVICE_FALLBACK")
        .bind("lms_sched_smktek_2026")
        .bind(now)
        .execute(&self.pool)
        .await
        .map_err(|e| e.to_string())?;

        // Seed complete users (SISWA, GURU with personal API keys, PENGAWAS)
        let demo_users = [
            (
                "USR-1",
                "SCH-SMAN1",
                "202600123",
                "Budi Santoso",
                "budi.santoso@sman1.sch.id",
                "081234567890",
                "SISWA",
                "XI IPA 1",
                "",
                "",
                "",
                "",
                0u8,
            ),
            (
                "USR-2",
                "SCH-SMAN1",
                "202600124",
                "Siti Aminah",
                "siti.aminah@sman1.sch.id",
                "081298765432",
                "SISWA",
                "XI IPA 1",
                "",
                "",
                "",
                "",
                1u8,
            ),
            (
                "USR-3",
                "SCH-SMAN1",
                "198501012010",
                "Rina Kartika, S.Pd.",
                "rina.kartika@sman1.sch.id",
                "081311223344",
                "PENGAWAS",
                "Ruang Lab 1",
                "",
                "",
                "",
                "",
                2u8,
            ),
            (
                "USR-4",
                "SCH-SMKTEK",
                "202600201",
                "Andi Pratama",
                "andi.pratama@smktek.sch.id",
                "081544556677",
                "SISWA",
                "XII TKJ 2",
                "",
                "",
                "",
                "",
                3u8,
            ),
            (
                "USR-GURU-1",
                "SCH-SMAN1",
                "198204152008",
                "Drs. Hendra Wijaya",
                "hendra.wijaya@sman1.sch.id",
                "081122334455",
                "GURU",
                "Guru Mapel",
                "Matematika & Fisika",
                "guru_live_hendra_2026",
                "https://lms.sman1.sch.id/api/question-bank/mtk",
                "lms_guru_mtk_demo",
                0u8,
            ),
            (
                "USR-GURU-2",
                "SCH-SMAN1",
                "199007202015",
                "Lestari Putri, S.Sn.",
                "lestari.putri@sman1.sch.id",
                "081255667788",
                "GURU",
                "Guru Mapel",
                "Seni Musik",
                "guru_live_lestari_2026",
                "https://lms.sman1.sch.id/api/question-bank/musik",
                "lms_guru_musik_demo",
                1u8,
            ),
        ];
        for (
            id,
            sch,
            code,
            name,
            email,
            phone,
            role,
            cls,
            specialty,
            tkey,
            lms_url,
            lms_key,
            seed,
        ) in demo_users
        {
            let portrait = generate_demo_portrait(seed);
            let emb_json = serde_json::to_string(&portrait.embedding).unwrap();
            sqlx::query(
                "INSERT INTO users (id, school_id, tenant_id, user_code, full_name, email, phone, role, class_name, subject_specialty, teacher_api_key, lms_question_bank_url, lms_api_key, status, face_image_b64, face_embedding_json, embedding_dim, face_enrolled_at_ms, created_at_ms, updated_at_ms)
                 VALUES ($1,$2,COALESCE((SELECT t.id FROM tenants t WHERE t.code = $2),'00000000-0000-4000-8000-000000000101'::uuid),$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,'ACTIVE',$13,$14,$15,$16,$16,$16)",
            )
            .bind(id)
            .bind(sch)
            .bind(code)
            .bind(name)
            .bind(email)
            .bind(phone)
            .bind(role)
            .bind(cls)
            .bind(specialty)
            .bind(tkey)
            .bind(lms_url)
            .bind(lms_key)
            .bind(portrait.thumbnail_data_uri)
            .bind(emb_json)
            .bind(portrait.embedding.len() as i64)
            .bind(now)
            .execute(&self.pool)
            .await
            .map_err(|e| e.to_string())?;
        }

        // Seed 12 mixed questions (3 chunks: 1-5, 6-10, 11-12) combining PG + math/music, Short Answer, & Essay with Photo OCR
        let sample_questions = vec![
            ExamQuestion {
                id: "q1".into(),
                prompt: "Jika 2x + 4 = 10, maka nilai x adalah ...".into(),
                prompt_html: "<p>Jika <strong>2x + 4 = 10</strong>, maka nilai <em>x</em> adalah ...</p>".into(),
                image_b64: String::new(),
                math_latex: "2x + 4 = 10 \\Rightarrow x = ?".into(),
                question_type: "multiple_choice".into(),
                options: vec![
                    ExamOption { key: "A".into(), label: "2".into(), label_html: "".into(), image_b64: "".into(), math_latex: "x = 2".into() },
                    ExamOption { key: "B".into(), label: "3".into(), label_html: "".into(), image_b64: "".into(), math_latex: "x = 3".into() },
                    ExamOption { key: "C".into(), label: "4".into(), label_html: "".into(), image_b64: "".into(), math_latex: "x = 4".into() },
                    ExamOption { key: "D".into(), label: "5".into(), label_html: "".into(), image_b64: "".into(), math_latex: "x = 5".into() },
                ],
                correct_answer: Some("B".into()),
                rubric_keywords: vec![],
                max_score: 5.0,
                allow_photo_answer: false,
                technical_terms: vec![],
            },
            ExamQuestion {
                id: "q2".into(),
                prompt: "Turunan pertama dari fungsi f(x) = 3x² - 4x + 7 adalah ...".into(),
                prompt_html: "<p>Tentukan turunan pertama <em>f'(x)</em> dari fungsi berikut:</p>".into(),
                image_b64: String::new(),
                math_latex: "f(x) = 3x^2 - 4x + 7".into(),
                question_type: "multiple_choice".into(),
                options: vec![
                    ExamOption { key: "A".into(), label: "6x - 4".into(), label_html: "".into(), image_b64: "".into(), math_latex: "6x - 4".into() },
                    ExamOption { key: "B".into(), label: "3x - 4".into(), label_html: "".into(), image_b64: "".into(), math_latex: "3x - 4".into() },
                    ExamOption { key: "C".into(), label: "6x + 7".into(), label_html: "".into(), image_b64: "".into(), math_latex: "6x + 7".into() },
                    ExamOption { key: "D".into(), label: "6x² - 4".into(), label_html: "".into(), image_b64: "".into(), math_latex: "6x^2 - 4".into() },
                ],
                correct_answer: Some("A".into()),
                rubric_keywords: vec![],
                max_score: 5.0,
                allow_photo_answer: false,
                technical_terms: vec![],
            },
            ExamQuestion {
                id: "q3".into(),
                prompt: "Hitung nilai dari sin(30°) + cos(60°).".into(),
                prompt_html: "<p>Hitung nilai trigonometri berikut:</p>".into(),
                image_b64: String::new(),
                math_latex: "\\sin(30^\\circ) + \\cos(60^\\circ) = ?".into(),
                question_type: "multiple_choice".into(),
                options: vec![
                    ExamOption { key: "A".into(), label: "0.5".into(), label_html: "".into(), image_b64: "".into(), math_latex: "\\frac{1}{2}".into() },
                    ExamOption { key: "B".into(), label: "1.0".into(), label_html: "".into(), image_b64: "".into(), math_latex: "1".into() },
                    ExamOption { key: "C".into(), label: "1.5".into(), label_html: "".into(), image_b64: "".into(), math_latex: "\\frac{3}{2}".into() },
                    ExamOption { key: "D".into(), label: "2.0".into(), label_html: "".into(), image_b64: "".into(), math_latex: "2".into() },
                ],
                correct_answer: Some("B".into()),
                rubric_keywords: vec![],
                max_score: 5.0,
                allow_photo_answer: false,
                technical_terms: vec![],
            },
            ExamQuestion {
                id: "q4".into(),
                prompt: "Sebuah dadu dilempar satu kali. Peluang munculnya mata dadu prima adalah ...".into(),
                prompt_html: "<p>Sebuah dadu bersisi enam dilempar satu kali. Peluang muncul mata dadu <strong>prima</strong> {2, 3, 5} adalah:</p>".into(),
                image_b64: String::new(),
                math_latex: "P(A) = \\frac{n(A)}{n(S)}".into(),
                question_type: "multiple_choice".into(),
                options: vec![
                    ExamOption { key: "A".into(), label: "1/6".into(), label_html: "".into(), image_b64: "".into(), math_latex: "\\frac{1}{6}".into() },
                    ExamOption { key: "B".into(), label: "1/3".into(), label_html: "".into(), image_b64: "".into(), math_latex: "\\frac{1}{3}".into() },
                    ExamOption { key: "C".into(), label: "1/2".into(), label_html: "".into(), image_b64: "".into(), math_latex: "\\frac{1}{2}".into() },
                    ExamOption { key: "D".into(), label: "2/3".into(), label_html: "".into(), image_b64: "".into(), math_latex: "\\frac{2}{3}".into() },
                ],
                correct_answer: Some("C".into()),
                rubric_keywords: vec![],
                max_score: 5.0,
                allow_photo_answer: false,
                technical_terms: vec![],
            },
            ExamQuestion {
                id: "q5".into(),
                prompt: "Tuliskan nilai akar positif dari x² - 16 = 0 (jawaban singkat).".into(),
                prompt_html: "<p>Tuliskan <strong>jawaban singkat</strong> berupa angka saja untuk akar positif persamaan berikut:</p>".into(),
                image_b64: String::new(),
                math_latex: "x^2 - 16 = 0,\\; x > 0".into(),
                question_type: "short_answer".into(),
                options: vec![],
                correct_answer: Some("4".into()),
                rubric_keywords: vec!["4".into()],
                max_score: 10.0,
                allow_photo_answer: false,
                technical_terms: vec![],
            },
            ExamQuestion {
                id: "q6".into(),
                prompt: "Nilai integral tentu ∫₀² 3x² dx adalah ...".into(),
                prompt_html: "<p>Hitung nilai integral tentu berikut:</p>".into(),
                image_b64: String::new(),
                math_latex: "\\int_{0}^{2} 3x^2\\,dx".into(),
                question_type: "multiple_choice".into(),
                options: vec![
                    ExamOption { key: "A".into(), label: "4".into(), label_html: "".into(), image_b64: "".into(), math_latex: "4".into() },
                    ExamOption { key: "B".into(), label: "6".into(), label_html: "".into(), image_b64: "".into(), math_latex: "6".into() },
                    ExamOption { key: "C".into(), label: "8".into(), label_html: "".into(), image_b64: "".into(), math_latex: "8".into() },
                    ExamOption { key: "D".into(), label: "12".into(), label_html: "".into(), image_b64: "".into(), math_latex: "12".into() },
                ],
                correct_answer: Some("C".into()),
                rubric_keywords: vec![],
                max_score: 5.0,
                allow_photo_answer: false,
                technical_terms: vec![],
            },
            ExamQuestion {
                id: "q7".into(),
                prompt: "Pada tangga nada G Mayor, nada manakah yang dinaikkan setengah laras (♯)?".into(),
                prompt_html: "<p><strong>Lintas Seni Musik:</strong> Pada tangga nada <em>G Mayor</em> (1 kres ♯), nada yang dinaikkan setengah laras adalah:</p>".into(),
                image_b64: String::new(),
                math_latex: "\\text{G - A - B - C - D - E - F\\sharp - G}".into(),
                question_type: "multiple_choice".into(),
                options: vec![
                    ExamOption { key: "A".into(), label: "C♯".into(), label_html: "".into(), image_b64: "".into(), math_latex: "C\\sharp".into() },
                    ExamOption { key: "B".into(), label: "F♯".into(), label_html: "".into(), image_b64: "".into(), math_latex: "F\\sharp".into() },
                    ExamOption { key: "C".into(), label: "B♭".into(), label_html: "".into(), image_b64: "".into(), math_latex: "B\\flat".into() },
                    ExamOption { key: "D".into(), label: "G♯".into(), label_html: "".into(), image_b64: "".into(), math_latex: "G\\sharp".into() },
                ],
                correct_answer: Some("B".into()),
                rubric_keywords: vec![],
                max_score: 5.0,
                allow_photo_answer: false,
                technical_terms: vec![],
            },
            ExamQuestion {
                id: "q8".into(),
                prompt: "Berapakah nilai determinan matriks A = [[4, 2], [1, 3]]?".into(),
                prompt_html: "<p>Hitung determinan matriks 2×2 berikut:</p>".into(),
                image_b64: String::new(),
                math_latex: "\\det\\begin{pmatrix}4 & 2\\\\1 & 3\\end{pmatrix} = (4\\cdot 3)-(2\\cdot 1)".into(),
                question_type: "short_answer".into(),
                options: vec![],
                correct_answer: Some("10".into()),
                rubric_keywords: vec!["10".into()],
                max_score: 10.0,
                allow_photo_answer: false,
                technical_terms: vec![],
            },
            ExamQuestion {
                id: "q9".into(),
                prompt: "Jika lim(x→2) (x² - 4)/(x - 2), maka nilainya adalah ...".into(),
                prompt_html: "<p>Tentukan nilai limit bentuk tak tentu berikut:</p>".into(),
                image_b64: String::new(),
                math_latex: "\\lim_{x \\to 2} \\frac{x^2 - 4}{x - 2}".into(),
                question_type: "multiple_choice".into(),
                options: vec![
                    ExamOption { key: "A".into(), label: "0".into(), label_html: "".into(), image_b64: "".into(), math_latex: "0".into() },
                    ExamOption { key: "B".into(), label: "2".into(), label_html: "".into(), image_b64: "".into(), math_latex: "2".into() },
                    ExamOption { key: "C".into(), label: "4".into(), label_html: "".into(), image_b64: "".into(), math_latex: "4".into() },
                    ExamOption { key: "D".into(), label: "∞".into(), label_html: "".into(), image_b64: "".into(), math_latex: "\\infty".into() },
                ],
                correct_answer: Some("C".into()),
                rubric_keywords: vec![],
                max_score: 5.0,
                allow_photo_answer: false,
                technical_terms: vec![],
            },
            ExamQuestion {
                id: "q10".into(),
                prompt: "Jelaskan secara singkat perbedaan barisan aritmetika dan barisan geometri beserta contoh rumusnya! (Boleh upload foto coretan rumus)".into(),
                prompt_html: "<p><strong>Essay:</strong> Jelaskan perbedaan <strong>barisan aritmetika</strong> dan <strong>barisan geometri</strong> beserta rumus suku ke-<em>n</em>! Anda boleh melampirkan foto coretan tulisan tangan (akan dibaca oleh OCR).</p>".into(),
                image_b64: String::new(),
                math_latex: "U_n = a + (n-1)b \\quad \\text{vs} \\quad U_n = a \\cdot r^{n-1}".into(),
                question_type: "essay".into(),
                options: vec![],
                correct_answer: Some("Barisan aritmetika memiliki beda konstan (b) dengan operasi penjumlahan, rumus U_n = a + (n-1)b. Barisan geometri memiliki rasio konstan (r) dengan operasi perkalian, rumus U_n = a * r^(n-1).".into()),
                rubric_keywords: vec!["beda konstan".into(), "penjumlahan".into(), "rasio konstan".into(), "perkalian".into(), "a + (n-1)b".into()],
                max_score: 20.0,
                allow_photo_answer: true,
                technical_terms: vec![],
            },
            ExamQuestion {
                id: "q11".into(),
                prompt: "Selesaikan persamaan kuadrat x² - 5x + 6 = 0 dengan langkah lengkap (foto coretan diperbolehkan).".into(),
                prompt_html: "<p><strong>Essay Matematika:</strong> Selesaikan persamaan kuadrat berikut dengan langkah pemfaktoran atau rumus ABC. <em>Foto penyelesaian tulisan tangan didukung oleh OCR Matematika!</em></p>".into(),
                image_b64: String::new(),
                math_latex: "x^2 - 5x + 6 = 0".into(),
                question_type: "essay".into(),
                options: vec![],
                correct_answer: Some("(x - 2)(x - 3) = 0 sehingga akar-akarnya adalah x1 = 2 dan x2 = 3.".into()),
                rubric_keywords: vec!["(x - 2)".into(), "(x - 3)".into(), "2".into(), "3".into()],
                max_score: 15.0,
                allow_photo_answer: true,
                technical_terms: vec![],
            },
            ExamQuestion {
                id: "q12".into(),
                prompt: "Tuliskan nama not balok ♩ ♪ ♫ dan jelaskan nilai ketukannya pada birama 4/4 (foto tulisan tangan musik didukung OCR).".into(),
                prompt_html: "<p><strong>Essay Seni Musik:</strong> Identifikasi simbol not <strong>♩ ♪ ♫</strong> dan jelaskan nilai ketukannya dalam birama 4/4!</p>".into(),
                image_b64: String::new(),
                math_latex: "\\frac{4}{4}:\\; \\text{♩ (1 ketuk)},\\; \\text{♪ (1/2 ketuk)}".into(),
                question_type: "essay".into(),
                options: vec![],
                correct_answer: Some("Not seperempat (♩) bernilai 1 ketuk, not seperdelapan (♪) bernilai 1/2 ketuk, dan dua not seperdelapan bergaris (♫) bernilai total 1 ketuk.".into()),
                rubric_keywords: vec!["seperempat".into(), "1 ketuk".into(), "seperdelapan".into(), "1/2 ketuk".into()],
                max_score: 10.0,
                allow_photo_answer: true,
                technical_terms: vec![],
            },
        ];

        sqlx::query(
            "INSERT INTO exams (id, school_id, tenant_id, title, subject, duration_minutes, is_active, created_by_user_id, teacher_name, target_classes, room_name, scheduled_start_iso, scheduled_end_iso, questions_json, created_at_ms)
             VALUES ($1,$2,COALESCE((SELECT t.id FROM tenants t WHERE t.code = $2),'00000000-0000-4000-8000-000000000101'::uuid),$3,$4,$5,TRUE,$6,$7,$8,$9,$10,$11,$12,$13)",
        )
        .bind("EX-2026-MTK-01")
        .bind("SCH-SMAN1")
        .bind("Penilaian Akhir Semester — Matematika & Lintas Minat")
        .bind("Matematika + Fisika + Musik")
        .bind(90i64)
        .bind("USR-GURU-1")
        .bind("Drs. Hendra Wijaya")
        .bind("XI IPA 1, XI IPA 2")
        .bind("Ruang Lab 1 / BYOD")
        .bind("2026-12-30T08:00:00+07:00")
        .bind("2026-12-30T09:30:00+07:00")
        .bind(serde_json::to_string(&sample_questions).unwrap())
        .bind(now)
        .execute(&self.pool)
        .await
        .map_err(|e| e.to_string())?;

        // Seed sample sessions, alerts, and essay answer
        sqlx::query(
            "INSERT INTO sessions (session_token, school_id, tenant_id, student_id, student_name, mode, exam_id, device_model, lock_status, violation_count, face_similarity, score, answered_count, last_seen_ms, created_at_ms)
             VALUES ('tok_demo_budi','SCH-SMAN1','00000000-0000-4000-8000-000000000101'::uuid,'202600123','Budi Santoso','API_KEY','EX-2026-MTK-01','Redmi 9A (2GB)','LOCKED_CHEAT',2,0.91,75.0,5,$1,$1)",
        )
        .bind(now - 120_000)
        .execute(&self.pool)
        .await
        .map_err(|e| e.to_string())?;

        sqlx::query(
            "INSERT INTO sessions (session_token, school_id, tenant_id, student_id, student_name, mode, exam_id, device_model, lock_status, violation_count, face_similarity, score, answered_count, last_seen_ms, created_at_ms)
             VALUES ('tok_demo_siti','SCH-SMAN1','00000000-0000-4000-8000-000000000101'::uuid,'202600124','Siti Aminah','LINK','EX-2026-MTK-01','ExamBrowser Linux','ACTIVE',1,0.95,100.0,3,$1,$1)",
        )
        .bind(now - 60_000)
        .execute(&self.pool)
        .await
        .map_err(|e| e.to_string())?;

        let sample_alerts = [
            (
                "tok_demo_budi",
                "SCH-SMAN1",
                "202600123",
                1i64,
                now - 500_000,
                "HEAD_TURN_EXCESSIVE",
                "CRITICAL",
                r#"{"message":"Menoleh 32° selama 2.7 detik"}"#,
            ),
            (
                "tok_demo_budi",
                "SCH-SMAN1",
                "202600123",
                2i64,
                now - 300_000,
                "WINDOW_FOCUS_LOST",
                "CRITICAL",
                r#"{"message":"Fokus layar hilang"}"#,
            ),
            (
                "tok_demo_budi",
                "SCH-SMAN1",
                "202600123",
                3i64,
                now - 250_000,
                "SUSPICIOUS_AUDIO",
                "CRITICAL",
                r#"{"message":"Suara percakapan 2.4 detik"}"#,
            ),
            (
                "tok_demo_siti",
                "SCH-SMAN1",
                "202600124",
                1i64,
                now - 200_000,
                "HEAD_TURN_EXCESSIVE",
                "CRITICAL",
                r#"{"message":"Menoleh 28° selama 2.6 detik"}"#,
            ),
            (
                "tok_demo_siti",
                "SCH-SMAN1",
                "202600124",
                2i64,
                now - 100_000,
                "NO_FACE_DETECTED",
                "WARN",
                r#"{"message":"Wajah keluar frame 3.1 detik"}"#,
            ),
        ];
        for (tok, sch, sid, lid, ts, evt, sev, pl) in sample_alerts {
            sqlx::query(
                "INSERT INTO alerts (session_token, school_id, tenant_id, student_id, local_id, timestamp_ms, event_type, severity, payload_json)
                 VALUES ($1,$2,COALESCE((SELECT t.id FROM tenants t WHERE t.code = $2),'00000000-0000-4000-8000-000000000101'::uuid),$3,$4,$5,$6,$7,$8) ON CONFLICT (session_token, local_id) DO NOTHING",
            )
            .bind(tok)
            .bind(sch)
            .bind(sid)
            .bind(lid)
            .bind(ts)
            .bind(evt)
            .bind(sev)
            .bind(pl)
            .execute(&self.pool)
            .await
            .map_err(|e| e.to_string())?;
        }

        sqlx::query(
            "INSERT INTO answers (exam_id, tenant_id, student_id, question_id, answer_value, answer_image_b64, ocr_text, updated_at_ms)
             VALUES ('EX-2026-MTK-01','00000000-0000-4000-8000-000000000101'::uuid,'202600123','q10','Barisan aritmetika punya beda konstan dengan penjumlahan rumus U_n = a + (n-1)b. Geometri punya rasio konstan.', '', 'U_n = a + (n-1)b dan U_n = a.r^(n-1)', $1)
             ON CONFLICT (exam_id, student_id, question_id) DO NOTHING",
        )
        .bind(now - 90_000)
        .execute(&self.pool)
        .await
        .map_err(|e| e.to_string())?;

        Ok(())
    }

    // ---------- Settings ----------

    pub async fn get_setting(&self, key: &str) -> Result<Option<String>, String> {
        sqlx::query_scalar("SELECT value FROM app_settings WHERE key=$1")
            .bind(key)
            .fetch_optional(&self.pool)
            .await
            .map_err(|e| e.to_string())
    }

    pub async fn set_setting(&self, key: &str, value: &str) -> Result<(), String> {
        sqlx::query(
            "INSERT INTO app_settings (key, value) VALUES ($1, $2)
             ON CONFLICT(key) DO UPDATE SET value = EXCLUDED.value",
        )
        .bind(key)
        .bind(value)
        .execute(&self.pool)
        .await
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    // ---------- Schools ----------

    fn parse_school_row(r: &PgRow) -> School {
        School {
            id: r.get(0),
            name: r.get(1),
            domain: r.get(2),
            api_key: r.get(3),
            supervisor_token: r.get(4),
            supervisor_token_hash: r.get(5),
            strict_face_match: r.get(6),
            local_face_key_mode: r.get(7),
            lms_schedule_api_key: r.get(8),
            lms_webhook_url: r.get(9),
            lms_webhook_api_key: r.get(10),
            created_at_ms: r.get(11),
        }
    }

    pub async fn list_schools(&self) -> Result<Vec<School>, String> {
        let rows = sqlx::query(
            "SELECT id, name, domain, api_key, supervisor_token, supervisor_token_hash, strict_face_match, local_face_key_mode, lms_schedule_api_key, lms_webhook_url, lms_webhook_api_key, created_at_ms
             FROM schools ORDER BY created_at_ms ASC",
        )
        .fetch_all(&self.pool)
        .await
        .map_err(|e| e.to_string())?;
        Ok(rows.iter().map(Self::parse_school_row).collect())
    }

    pub async fn find_school_by_api_key(&self, api_key: &str) -> Result<Option<School>, String> {
        let row = sqlx::query(
            "SELECT id, name, domain, api_key, supervisor_token, supervisor_token_hash, strict_face_match, local_face_key_mode, lms_schedule_api_key, lms_webhook_url, lms_webhook_api_key, created_at_ms
             FROM schools WHERE api_key = $1",
        )
        .bind(api_key.trim())
        .fetch_optional(&self.pool)
        .await
        .map_err(|e| e.to_string())?;
        Ok(row.as_ref().map(Self::parse_school_row))
    }

    #[allow(dead_code)]
    pub async fn find_school_by_lms_schedule_key(
        &self,
        key: &str,
    ) -> Result<Option<School>, String> {
        let row = sqlx::query(
            "SELECT id, name, domain, api_key, supervisor_token, supervisor_token_hash, strict_face_match, local_face_key_mode, lms_schedule_api_key, lms_webhook_url, lms_webhook_api_key, created_at_ms
             FROM schools WHERE lms_schedule_api_key = $1 AND lms_schedule_api_key != ''",
        )
        .bind(key.trim())
        .fetch_optional(&self.pool)
        .await
        .map_err(|e| e.to_string())?;
        Ok(row.as_ref().map(Self::parse_school_row))
    }

    pub async fn find_school_by_id(&self, id: &str) -> Result<Option<School>, String> {
        let row = sqlx::query(
            "SELECT id, name, domain, api_key, supervisor_token, supervisor_token_hash, strict_face_match, local_face_key_mode, lms_schedule_api_key, lms_webhook_url, lms_webhook_api_key, created_at_ms
             FROM schools WHERE id = $1",
        )
        .bind(id)
        .fetch_optional(&self.pool)
        .await
        .map_err(|e| e.to_string())?;
        Ok(row.as_ref().map(Self::parse_school_row))
    }

    pub async fn create_school(
        &self,
        name: &str,
        domain: &str,
        strict_face_match: bool,
        local_face_key_mode: &str,
    ) -> Result<School, String> {
        let id = format!("SCH-{}", generate_random_hex(3).to_ascii_uppercase());
        let api_key = generate_api_key(name);
        let sup_token = generate_supervisor_token();
        let sup_hash = sha256_hex(&sup_token);
        let lms_sched_key = generate_lms_schedule_key(name);
        let mode = if local_face_key_mode == "DEVICE_FALLBACK" {
            "DEVICE_FALLBACK"
        } else {
            "SERVER_MASTER"
        };
        let now = now_ms();
        sqlx::query(
            "INSERT INTO schools (id, tenant_id, name, domain, api_key, supervisor_token, supervisor_token_hash, strict_face_match, local_face_key_mode, lms_schedule_api_key, lms_webhook_url, lms_webhook_api_key, created_at_ms)
             VALUES ($1,gen_random_uuid(),$2,$3,$4,$5,$6,$7,$8,$9,'','',$10)",
        )
        .bind(&id)
        .bind(name.trim())
        .bind(domain.trim())
        .bind(&api_key)
        .bind(&sup_token)
        .bind(&sup_hash)
        .bind(strict_face_match)
        .bind(mode)
        .bind(&lms_sched_key)
        .bind(now)
        .execute(&self.pool)
        .await
        .map_err(|e| format!("create_school failed: {e}"))?;
        Ok(School {
            id,
            name: name.trim().to_string(),
            domain: domain.trim().to_string(),
            api_key,
            supervisor_token: sup_token,
            supervisor_token_hash: sup_hash,
            strict_face_match,
            local_face_key_mode: mode.to_string(),
            lms_schedule_api_key: lms_sched_key,
            lms_webhook_url: String::new(),
            lms_webhook_api_key: String::new(),
            created_at_ms: now,
        })
    }

    pub async fn update_school(
        &self,
        id: &str,
        name: Option<String>,
        domain: Option<String>,
        strict_face_match: Option<bool>,
        local_face_key_mode: Option<String>,
    ) -> Result<School, String> {
        let mut s = self
            .find_school_by_id(id)
            .await?
            .ok_or_else(|| "Sekolah tidak ditemukan".to_string())?;
        if let Some(v) = name {
            if !v.trim().is_empty() {
                s.name = v.trim().to_string();
            }
        }
        if let Some(v) = domain {
            if !v.trim().is_empty() {
                s.domain = v.trim().to_string();
            }
        }
        if let Some(v) = strict_face_match {
            s.strict_face_match = v;
        }
        if let Some(v) = local_face_key_mode {
            s.local_face_key_mode = if v == "DEVICE_FALLBACK" {
                "DEVICE_FALLBACK".to_string()
            } else {
                "SERVER_MASTER".to_string()
            };
        }
        sqlx::query(
            "UPDATE schools SET name=$1, domain=$2, strict_face_match=$3, local_face_key_mode=$4 WHERE id=$5",
        )
        .bind(&s.name)
        .bind(&s.domain)
        .bind(s.strict_face_match)
        .bind(&s.local_face_key_mode)
        .bind(id)
        .execute(&self.pool)
        .await
        .map_err(|e| e.to_string())?;
        Ok(s)
    }

    pub async fn update_school_lms_config(
        &self,
        id: &str,
        webhook_url: &str,
        webhook_api_key: &str,
    ) -> Result<School, String> {
        let mut s = self
            .find_school_by_id(id)
            .await?
            .ok_or_else(|| "Sekolah tidak ditemukan".to_string())?;
        s.lms_webhook_url = webhook_url.trim().to_string();
        s.lms_webhook_api_key = webhook_api_key.trim().to_string();
        sqlx::query("UPDATE schools SET lms_webhook_url=$1, lms_webhook_api_key=$2 WHERE id=$3")
            .bind(&s.lms_webhook_url)
            .bind(&s.lms_webhook_api_key)
            .bind(id)
            .execute(&self.pool)
            .await
            .map_err(|e| e.to_string())?;
        Ok(s)
    }

    pub async fn rotate_school_keys(&self, id: &str) -> Result<School, String> {
        let mut s = self
            .find_school_by_id(id)
            .await?
            .ok_or_else(|| "Sekolah tidak ditemukan".to_string())?;
        s.api_key = generate_api_key(&s.name);
        s.supervisor_token = generate_supervisor_token();
        s.supervisor_token_hash = sha256_hex(&s.supervisor_token);
        s.lms_schedule_api_key = generate_lms_schedule_key(&s.name);
        sqlx::query(
            "UPDATE schools SET api_key=$1, supervisor_token=$2, supervisor_token_hash=$3, lms_schedule_api_key=$4 WHERE id=$5",
        )
        .bind(&s.api_key)
        .bind(&s.supervisor_token)
        .bind(&s.supervisor_token_hash)
        .bind(&s.lms_schedule_api_key)
        .bind(id)
        .execute(&self.pool)
        .await
        .map_err(|e| e.to_string())?;
        Ok(s)
    }

    // ---------- Users & Face Data ----------

    fn parse_user_row(r: &PgRow) -> UserWithEmbedding {
        let emb_json: String = r.get(10);
        let embedding: Option<Vec<f32>> = if emb_json.trim().is_empty() {
            None
        } else {
            serde_json::from_str(&emb_json).ok()
        };
        let dim: usize = r.get::<i64, _>(11).max(0) as usize;
        UserWithEmbedding {
            user: UserPublic {
                id: r.get(0),
                school_id: r.get(1),
                school_name: r.get(15),
                user_code: r.get(2),
                full_name: r.get(3),
                email: r.get(4),
                phone: r.get(5),
                role: r.get(6),
                class_name: r.get(7),
                subject_specialty: r.get(16),
                teacher_api_key: r.get(17),
                lms_question_bank_url: r.get(18),
                lms_api_key: r.get(19),
                status: r.get(8),
                face_image_b64: r.get(9),
                has_face_embedding: embedding.is_some(),
                embedding_dim: dim,
                face_enrolled_at_ms: r.get(12),
                created_at_ms: r.get(13),
                updated_at_ms: r.get(14),
            },
            face_embedding: embedding,
        }
    }

    pub async fn list_users(&self) -> Result<Vec<UserPublic>, String> {
        let rows = sqlx::query(
            "SELECT u.id, u.school_id, u.user_code, u.full_name, u.email, u.phone, u.role, u.class_name, u.status,
                    u.face_image_b64, u.face_embedding_json, u.embedding_dim, u.face_enrolled_at_ms, u.created_at_ms, u.updated_at_ms,
                    COALESCE(s.name, u.school_id) AS school_name,
                    u.subject_specialty, u.teacher_api_key, u.lms_question_bank_url, u.lms_api_key
             FROM users u
             LEFT JOIN schools s ON s.id = u.school_id
             ORDER BY u.updated_at_ms DESC",
        )
        .fetch_all(&self.pool)
        .await
        .map_err(|e| e.to_string())?;
        Ok(rows.iter().map(|r| Self::parse_user_row(r).user).collect())
    }

    pub async fn find_user_by_id(&self, id: &str) -> Result<Option<UserWithEmbedding>, String> {
        let row = sqlx::query(
            "SELECT u.id, u.school_id, u.user_code, u.full_name, u.email, u.phone, u.role, u.class_name, u.status,
                    u.face_image_b64, u.face_embedding_json, u.embedding_dim, u.face_enrolled_at_ms, u.created_at_ms, u.updated_at_ms,
                    COALESCE(s.name, u.school_id) AS school_name,
                    u.subject_specialty, u.teacher_api_key, u.lms_question_bank_url, u.lms_api_key
             FROM users u
             LEFT JOIN schools s ON s.id = u.school_id
             WHERE u.id = $1",
        )
        .bind(id)
        .fetch_optional(&self.pool)
        .await
        .map_err(|e| e.to_string())?;
        Ok(row.as_ref().map(Self::parse_user_row))
    }

    #[allow(dead_code)]
    pub async fn find_user_by_teacher_api_key(
        &self,
        key: &str,
    ) -> Result<Option<UserWithEmbedding>, String> {
        let row = sqlx::query(
            "SELECT u.id, u.school_id, u.user_code, u.full_name, u.email, u.phone, u.role, u.class_name, u.status,
                    u.face_image_b64, u.face_embedding_json, u.embedding_dim, u.face_enrolled_at_ms, u.created_at_ms, u.updated_at_ms,
                    COALESCE(s.name, u.school_id) AS school_name,
                    u.subject_specialty, u.teacher_api_key, u.lms_question_bank_url, u.lms_api_key
             FROM users u
             LEFT JOIN schools s ON s.id = u.school_id
             WHERE u.teacher_api_key = $1 AND u.teacher_api_key != '' AND u.role = 'GURU'",
        )
        .bind(key.trim())
        .fetch_optional(&self.pool)
        .await
        .map_err(|e| e.to_string())?;
        Ok(row.as_ref().map(Self::parse_user_row))
    }

    pub async fn find_user_by_code(
        &self,
        school_id: &str,
        user_code: &str,
    ) -> Result<Option<UserWithEmbedding>, String> {
        let row = sqlx::query(
            "SELECT u.id, u.school_id, u.user_code, u.full_name, u.email, u.phone, u.role, u.class_name, u.status,
                    u.face_image_b64, u.face_embedding_json, u.embedding_dim, u.face_enrolled_at_ms, u.created_at_ms, u.updated_at_ms,
                    COALESCE(s.name, u.school_id) AS school_name,
                    u.subject_specialty, u.teacher_api_key, u.lms_question_bank_url, u.lms_api_key
             FROM users u
             LEFT JOIN schools s ON s.id = u.school_id
             WHERE u.school_id = $1 AND u.user_code = $2",
        )
        .bind(school_id)
        .bind(user_code.trim())
        .fetch_optional(&self.pool)
        .await
        .map_err(|e| e.to_string())?;
        Ok(row.as_ref().map(Self::parse_user_row))
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn create_user(
        &self,
        school_id: &str,
        user_code: &str,
        full_name: &str,
        email: &str,
        phone: &str,
        role: &str,
        class_name: &str,
        subject_specialty: &str,
        lms_question_bank_url: &str,
        lms_api_key: &str,
        status: &str,
        face_thumb_uri: Option<String>,
        face_embedding: Option<Vec<f32>>,
    ) -> Result<UserPublic, String> {
        let id = format!("USR-{}", generate_random_hex(4).to_ascii_uppercase());
        let now = now_ms();
        let role_up = role.trim().to_ascii_uppercase();
        let teacher_api_key = if role_up == "GURU" {
            generate_teacher_api_key(full_name)
        } else {
            String::new()
        };
        let (face_img, emb_json, dim, enrolled_at) = match (face_thumb_uri, face_embedding) {
            (Some(img), Some(emb)) => (
                img,
                serde_json::to_string(&emb).unwrap_or_default(),
                emb.len() as i64,
                Some(now),
            ),
            _ => (String::new(), String::new(), 0i64, None),
        };
        sqlx::query(
            "INSERT INTO users (id, school_id, tenant_id, user_code, full_name, email, phone, role, class_name, subject_specialty, teacher_api_key, lms_question_bank_url, lms_api_key, status, face_image_b64, face_embedding_json, embedding_dim, face_enrolled_at_ms, created_at_ms, updated_at_ms)
             VALUES ($1,$2,COALESCE((SELECT t.id FROM tenants t WHERE t.code = $2),'00000000-0000-4000-8000-000000000101'::uuid),$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18,$18)",
        )
        .bind(&id)
        .bind(school_id.trim())
        .bind(user_code.trim())
        .bind(full_name.trim())
        .bind(email.trim())
        .bind(phone.trim())
        .bind(role_up)
        .bind(class_name.trim())
        .bind(subject_specialty.trim())
        .bind(teacher_api_key)
        .bind(lms_question_bank_url.trim())
        .bind(lms_api_key.trim())
        .bind(status.trim().to_ascii_uppercase())
        .bind(face_img)
        .bind(emb_json)
        .bind(dim)
        .bind(enrolled_at)
        .bind(now)
        .execute(&self.pool)
        .await
        .map_err(|e| format!("Gagal menyimpan user (cek duplikasi NIS/NIP): {e}"))?;
        Ok(self.find_user_by_id(&id).await?.unwrap().user)
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn update_user(
        &self,
        id: &str,
        school_id: &str,
        user_code: &str,
        full_name: &str,
        email: &str,
        phone: &str,
        role: &str,
        class_name: &str,
        subject_specialty: &str,
        lms_question_bank_url: &str,
        lms_api_key: &str,
        status: &str,
        new_face_thumb_uri: Option<String>,
        new_face_embedding: Option<Vec<f32>>,
    ) -> Result<UserPublic, String> {
        let existing = self
            .find_user_by_id(id)
            .await?
            .ok_or_else(|| "User tidak ditemukan".to_string())?;
        let now = now_ms();
        let role_up = role.trim().to_ascii_uppercase();
        let teacher_api_key = if role_up == "GURU" {
            if existing.user.teacher_api_key.is_empty() {
                generate_teacher_api_key(full_name)
            } else {
                existing.user.teacher_api_key
            }
        } else {
            String::new()
        };

        let (face_img, emb_json, dim, enrolled_at) = match (new_face_thumb_uri, new_face_embedding)
        {
            (Some(img), Some(emb)) => (
                img,
                serde_json::to_string(&emb).unwrap_or_default(),
                emb.len() as i64,
                Some(now),
            ),
            _ => (
                existing.user.face_image_b64,
                existing
                    .face_embedding
                    .map(|v| serde_json::to_string(&v).unwrap_or_default())
                    .unwrap_or_default(),
                existing.user.embedding_dim as i64,
                existing.user.face_enrolled_at_ms,
            ),
        };

        sqlx::query(
            "UPDATE users SET school_id=$1, user_code=$2, full_name=$3, email=$4, phone=$5, role=$6, class_name=$7,
                    subject_specialty=$8, teacher_api_key=$9, lms_question_bank_url=$10, lms_api_key=$11, status=$12,
                    face_image_b64=$13, face_embedding_json=$14, embedding_dim=$15, face_enrolled_at_ms=$16, updated_at_ms=$17
             WHERE id=$18",
        )
        .bind(school_id.trim())
        .bind(user_code.trim())
        .bind(full_name.trim())
        .bind(email.trim())
        .bind(phone.trim())
        .bind(role_up)
        .bind(class_name.trim())
        .bind(subject_specialty.trim())
        .bind(teacher_api_key)
        .bind(lms_question_bank_url.trim())
        .bind(lms_api_key.trim())
        .bind(status.trim().to_ascii_uppercase())
        .bind(face_img)
        .bind(emb_json)
        .bind(dim)
        .bind(enrolled_at)
        .bind(now)
        .bind(id)
        .execute(&self.pool)
        .await
        .map_err(|e| format!("Gagal update user: {e}"))?;
        Ok(self.find_user_by_id(id).await?.unwrap().user)
    }

    pub async fn rotate_teacher_api_key(&self, id: &str) -> Result<UserPublic, String> {
        let existing = self
            .find_user_by_id(id)
            .await?
            .ok_or_else(|| "User tidak ditemukan".to_string())?;
        if existing.user.role != "GURU" {
            return Err("Hanya user dengan role GURU yang memiliki Teacher API Key".to_string());
        }
        let new_key = generate_teacher_api_key(&existing.user.full_name);
        sqlx::query("UPDATE users SET teacher_api_key=$1, updated_at_ms=$2 WHERE id=$3")
            .bind(new_key)
            .bind(now_ms())
            .bind(id)
            .execute(&self.pool)
            .await
            .map_err(|e| e.to_string())?;
        Ok(self.find_user_by_id(id).await?.unwrap().user)
    }

    pub async fn delete_user(&self, id: &str) -> Result<bool, String> {
        let res = sqlx::query("DELETE FROM users WHERE id = $1")
            .bind(id)
            .execute(&self.pool)
            .await
            .map_err(|e| e.to_string())?;
        Ok(res.rows_affected() > 0)
    }

    // ---------- Exams ----------

    fn parse_exam_row(r: &PgRow) -> ExamRecord {
        let q_json: String = r.get(6);
        let questions: Vec<ExamQuestion> = serde_json::from_str(&q_json).unwrap_or_default();
        ExamRecord {
            id: r.get(0),
            school_id: r.get(1),
            title: r.get(2),
            subject: r.get(3),
            duration_minutes: r.get::<i64, _>(4).max(0) as u32,
            is_active: r.get(5),
            questions,
            created_at_ms: r.get(7),
            created_by_user_id: r.get(8),
            teacher_name: r.get(9),
            target_classes: r.get(10),
            room_name: r.get(11),
            scheduled_start_iso: r.get(12),
            scheduled_end_iso: r.get(13),
        }
    }

    pub async fn list_exams(&self) -> Result<Vec<ExamRecord>, String> {
        let rows = sqlx::query(
            "SELECT id, school_id, title, subject, duration_minutes, is_active, questions_json, created_at_ms,
                    created_by_user_id, teacher_name, target_classes, room_name, scheduled_start_iso, scheduled_end_iso
             FROM exams ORDER BY created_at_ms DESC",
        )
        .fetch_all(&self.pool)
        .await
        .map_err(|e| e.to_string())?;
        Ok(rows.iter().map(Self::parse_exam_row).collect())
    }

    pub async fn list_exams_by_teacher(&self, teacher_id: &str) -> Result<Vec<ExamRecord>, String> {
        let rows = sqlx::query(
            "SELECT id, school_id, title, subject, duration_minutes, is_active, questions_json, created_at_ms,
                    created_by_user_id, teacher_name, target_classes, room_name, scheduled_start_iso, scheduled_end_iso
             FROM exams WHERE created_by_user_id = $1 ORDER BY created_at_ms DESC",
        )
        .bind(teacher_id)
        .fetch_all(&self.pool)
        .await
        .map_err(|e| e.to_string())?;
        Ok(rows.iter().map(Self::parse_exam_row).collect())
    }

    pub async fn list_schedules_for_school(
        &self,
        school_id: &str,
    ) -> Result<Vec<LmsScheduleItem>, String> {
        let exams = self.list_exams().await?;
        Ok(exams
            .into_iter()
            .filter(|e| e.school_id == school_id)
            .map(|e| LmsScheduleItem {
                exambrowser_url: format!("/ujian/{}", e.id),
                apk_link_url: format!("/exam/{}", e.id),
                total_questions: e.questions.len(),
                exam_id: e.id,
                title: e.title,
                subject: e.subject,
                teacher_name: e.teacher_name,
                target_classes: e.target_classes,
                room_name: e.room_name,
                scheduled_start_iso: e.scheduled_start_iso,
                scheduled_end_iso: e.scheduled_end_iso,
                duration_minutes: e.duration_minutes,
                is_active: e.is_active,
            })
            .collect())
    }

    pub async fn find_exam_by_id(&self, id: &str) -> Result<Option<ExamRecord>, String> {
        let row = sqlx::query(
            "SELECT id, school_id, title, subject, duration_minutes, is_active, questions_json, created_at_ms,
                    created_by_user_id, teacher_name, target_classes, room_name, scheduled_start_iso, scheduled_end_iso
             FROM exams WHERE id = $1",
        )
        .bind(id)
        .fetch_optional(&self.pool)
        .await
        .map_err(|e| e.to_string())?;
        Ok(row.as_ref().map(Self::parse_exam_row))
    }

    pub async fn find_active_exam_for_school(
        &self,
        school_id: &str,
    ) -> Result<Option<ExamRecord>, String> {
        let row = sqlx::query(
            "SELECT id, school_id, title, subject, duration_minutes, is_active, questions_json, created_at_ms,
                    created_by_user_id, teacher_name, target_classes, room_name, scheduled_start_iso, scheduled_end_iso
             FROM exams WHERE school_id = $1 AND is_active = TRUE ORDER BY created_at_ms DESC LIMIT 1",
        )
        .bind(school_id)
        .fetch_optional(&self.pool)
        .await
        .map_err(|e| e.to_string())?;
        Ok(row.as_ref().map(Self::parse_exam_row))
    }

    pub async fn create_exam(&self, exam: ExamRecord) -> Result<ExamRecord, String> {
        let q_json = serde_json::to_string(&exam.questions).map_err(|e| e.to_string())?;
        sqlx::query(
            "INSERT INTO exams (id, school_id, tenant_id, title, subject, duration_minutes, is_active, created_by_user_id, teacher_name, target_classes, room_name, scheduled_start_iso, scheduled_end_iso, questions_json, created_at_ms)
             VALUES ($1,$2,COALESCE((SELECT t.id FROM tenants t WHERE t.code = $2),'00000000-0000-4000-8000-000000000101'::uuid),$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14)
             ON CONFLICT(id) DO UPDATE SET
               school_id=EXCLUDED.school_id, title=EXCLUDED.title, subject=EXCLUDED.subject,
               duration_minutes=EXCLUDED.duration_minutes, is_active=EXCLUDED.is_active,
               created_by_user_id=EXCLUDED.created_by_user_id, teacher_name=EXCLUDED.teacher_name,
               target_classes=EXCLUDED.target_classes, room_name=EXCLUDED.room_name,
               scheduled_start_iso=EXCLUDED.scheduled_start_iso, scheduled_end_iso=EXCLUDED.scheduled_end_iso,
               questions_json=EXCLUDED.questions_json",
        )
        .bind(&exam.id)
        .bind(&exam.school_id)
        .bind(&exam.title)
        .bind(&exam.subject)
        .bind(exam.duration_minutes as i64)
        .bind(exam.is_active)
        .bind(&exam.created_by_user_id)
        .bind(&exam.teacher_name)
        .bind(&exam.target_classes)
        .bind(&exam.room_name)
        .bind(&exam.scheduled_start_iso)
        .bind(&exam.scheduled_end_iso)
        .bind(q_json)
        .bind(exam.created_at_ms)
        .execute(&self.pool)
        .await
        .map_err(|e| format!("create_exam failed: {e}"))?;
        Ok(exam)
    }

    pub async fn delete_exam(&self, id: &str) -> Result<bool, String> {
        let res = sqlx::query("DELETE FROM exams WHERE id = $1")
            .bind(id)
            .execute(&self.pool)
            .await
            .map_err(|e| e.to_string())?;
        Ok(res.rows_affected() > 0)
    }

    // ---------- Sessions, Alerts & Answers ----------

    #[allow(clippy::too_many_arguments)]
    pub async fn create_session(
        &self,
        school_id: &str,
        student_id: &str,
        student_name: &str,
        mode: &str,
        exam_id: Option<&str>,
        device_model: &str,
        face_similarity: Option<f32>,
    ) -> Result<SessionRecord, String> {
        let token = format!("tok_{}", generate_random_hex(20));
        let now = now_ms();
        sqlx::query(
            "INSERT INTO sessions (session_token, school_id, tenant_id, student_id, student_name, mode, exam_id, device_model, lock_status, violation_count, face_similarity, answered_count, last_seen_ms, created_at_ms)
             VALUES ($1,$2,COALESCE((SELECT t.id FROM tenants t WHERE t.code = $2),'00000000-0000-4000-8000-000000000101'::uuid),$3,$4,$5,$6,$7,'ACTIVE',0,$8,0,$9,$9)",
        )
        .bind(&token)
        .bind(school_id)
        .bind(student_id)
        .bind(student_name)
        .bind(mode)
        .bind(exam_id)
        .bind(device_model)
        .bind(face_similarity)
        .bind(now)
        .execute(&self.pool)
        .await
        .map_err(|e| e.to_string())?;
        Ok(SessionRecord {
            session_token: token,
            school_id: school_id.to_string(),
            student_id: student_id.to_string(),
            student_name: student_name.to_string(),
            mode: mode.to_string(),
            exam_id: exam_id.map(|s| s.to_string()),
            device_model: device_model.to_string(),
            lock_status: "ACTIVE".to_string(),
            violation_count: 0,
            face_similarity,
            score: None,
            answered_count: 0,
            last_seen_ms: now,
            created_at_ms: now,
        })
    }

    pub async fn find_session(&self, token: &str) -> Result<Option<SessionRecord>, String> {
        let row = sqlx::query(
            "SELECT session_token, school_id, student_id, student_name, mode, exam_id, device_model, lock_status, violation_count, face_similarity, score, answered_count, last_seen_ms, created_at_ms
             FROM sessions WHERE session_token = $1",
        )
        .bind(token)
        .fetch_optional(&self.pool)
        .await
        .map_err(|e| e.to_string())?;
        Ok(row.map(|r| SessionRecord {
            session_token: r.get(0),
            school_id: r.get(1),
            student_id: r.get(2),
            student_name: r.get(3),
            mode: r.get(4),
            exam_id: r.get(5),
            device_model: r.get(6),
            lock_status: r.get(7),
            violation_count: r.get::<i64, _>(8).max(0) as u32,
            face_similarity: r.get(9),
            score: r.get(10),
            answered_count: r.get::<i64, _>(11).max(0) as usize,
            last_seen_ms: r.get(12),
            created_at_ms: r.get(13),
        }))
    }

    pub async fn list_sessions(&self) -> Result<Vec<SessionRecord>, String> {
        let rows = sqlx::query(
            "SELECT session_token, school_id, student_id, student_name, mode, exam_id, device_model, lock_status, violation_count, face_similarity, score, answered_count, last_seen_ms, created_at_ms
             FROM sessions ORDER BY last_seen_ms DESC LIMIT 200",
        )
        .fetch_all(&self.pool)
        .await
        .map_err(|e| e.to_string())?;
        Ok(rows
            .into_iter()
            .map(|r| SessionRecord {
                session_token: r.get(0),
                school_id: r.get(1),
                student_id: r.get(2),
                student_name: r.get(3),
                mode: r.get(4),
                exam_id: r.get(5),
                device_model: r.get(6),
                lock_status: r.get(7),
                violation_count: r.get::<i64, _>(8).max(0) as u32,
                face_similarity: r.get(9),
                score: r.get(10),
                answered_count: r.get::<i64, _>(11).max(0) as usize,
                last_seen_ms: r.get(12),
                created_at_ms: r.get(13),
            })
            .collect())
    }

    pub async fn update_session_status(
        &self,
        token: &str,
        lock_status: &str,
        violation_count: Option<u32>,
    ) -> Result<(), String> {
        let now = now_ms();
        let is_perm = lock_status == "PERMANENT_LOCK";
        if let Some(vc) = violation_count {
            sqlx::query(
                "UPDATE sessions SET lock_status=$1, permanent_lock=$2, violation_count=$3, last_seen_ms=$4 WHERE session_token=$5",
            )
            .bind(lock_status)
            .bind(is_perm)
            .bind(vc as i64)
            .bind(now)
            .bind(token)
            .execute(&self.pool)
            .await
            .map_err(|e| e.to_string())?;
        } else {
            sqlx::query(
                "UPDATE sessions SET lock_status=$1, permanent_lock=$2, last_seen_ms=$3 WHERE session_token=$4",
            )
            .bind(lock_status)
            .bind(is_perm)
            .bind(now)
            .bind(token)
            .execute(&self.pool)
            .await
            .map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn insert_alert(
        &self,
        session_token: &str,
        school_id: &str,
        student_id: &str,
        local_id: i64,
        timestamp_ms: i64,
        event_type: &str,
        severity: &str,
        payload_json: &str,
    ) -> Result<(), String> {
        sqlx::query(
            "INSERT INTO alerts (session_token, school_id, tenant_id, student_id, local_id, timestamp_ms, event_type, severity, payload_json)
             VALUES ($1,$2,COALESCE((SELECT t.id FROM tenants t WHERE t.code = $2),'00000000-0000-4000-8000-000000000101'::uuid),$3,$4,$5,$6,$7,$8) ON CONFLICT (session_token, local_id) DO NOTHING",
        )
        .bind(session_token)
        .bind(school_id)
        .bind(student_id)
        .bind(local_id)
        .bind(timestamp_ms)
        .bind(event_type)
        .bind(severity)
        .bind(payload_json)
        .execute(&self.pool)
        .await
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub async fn list_alerts(&self) -> Result<Vec<AlertRecord>, String> {
        let rows = sqlx::query(
            "SELECT id, session_token, school_id, student_id, local_id, timestamp_ms, event_type, severity, payload_json
             FROM alerts ORDER BY timestamp_ms DESC, id DESC LIMIT 300",
        )
        .fetch_all(&self.pool)
        .await
        .map_err(|e| e.to_string())?;
        Ok(rows
            .into_iter()
            .map(|r| AlertRecord {
                id: r.get(0),
                session_token: r.get(1),
                school_id: r.get(2),
                student_id: r.get(3),
                local_id: r.get(4),
                timestamp_ms: r.get(5),
                event_type: r.get(6),
                severity: r.get(7),
                payload_json: r.get(8),
            })
            .collect())
    }

    pub async fn save_answers_and_grade(
        &self,
        exam_id: &str,
        student_id: &str,
        student_name: &str,
        answers: &[IncomingAnswer],
        session_token: Option<&str>,
        source: &str,
    ) -> Result<SubmissionRecord, String> {
        let now = now_ms();
        for a in answers {
            let eff_ts = if a.updated_at_ms > 0 {
                a.updated_at_ms
            } else {
                now
            };
            let img = a.answer_image_b64.as_deref().unwrap_or("");
            let ocr = a.ocr_text.as_deref().unwrap_or("");
            sqlx::query(
                "INSERT INTO answers (exam_id, tenant_id, student_id, question_id, answer_value, answer_image_b64, ocr_text, updated_at_ms)
                 VALUES ($1,COALESCE((SELECT e.tenant_id FROM exams e WHERE e.id = $1),'00000000-0000-4000-8000-000000000101'::uuid),$2,$3,$4,$5,$6,$7)
                 ON CONFLICT(exam_id, student_id, question_id) DO UPDATE SET
                   answer_value=EXCLUDED.answer_value,
                   answer_image_b64=CASE WHEN EXCLUDED.answer_image_b64 != '' THEN EXCLUDED.answer_image_b64 ELSE answers.answer_image_b64 END,
                   ocr_text=CASE WHEN EXCLUDED.ocr_text != '' THEN EXCLUDED.ocr_text ELSE answers.ocr_text END,
                   updated_at_ms=EXCLUDED.updated_at_ms",
            )
            .bind(exam_id)
            .bind(student_id)
            .bind(&a.question_id)
            .bind(&a.answer_value)
            .bind(img)
            .bind(ocr)
            .bind(eff_ts)
            .execute(&self.pool)
            .await
            .map_err(|e| e.to_string())?;
        }

        let ans_rows = sqlx::query(
            "SELECT question_id, answer_value FROM answers WHERE exam_id=$1 AND student_id=$2",
        )
        .bind(exam_id)
        .bind(student_id)
        .fetch_all(&self.pool)
        .await
        .map_err(|e| e.to_string())?;
        let ans_map: HashMap<String, String> = ans_rows
            .into_iter()
            .map(|r| (r.get::<String, _>(0), r.get::<String, _>(1)))
            .collect();

        let mut total_mcq = 0u32;
        let mut correct_count = 0u32;
        if let Some(exam) = self.find_exam_by_id(exam_id).await? {
            for q in exam.questions {
                if q.question_type != "essay" {
                    if let Some(expected) = q.correct_answer {
                        if !expected.trim().is_empty() {
                            total_mcq += 1;
                            if let Some(got) = ans_map.get(&q.id) {
                                if got.trim().eq_ignore_ascii_case(expected.trim()) {
                                    correct_count += 1;
                                }
                            }
                        }
                    }
                }
            }
        }
        let score = if total_mcq > 0 {
            (correct_count as f32 / total_mcq as f32) * 100.0
        } else {
            0.0
        };

        if let Some(tok) = session_token {
            sqlx::query(
                "UPDATE sessions SET exam_id=$1, score=$2, answered_count=$3, last_seen_ms=$4 WHERE session_token=$5",
            )
            .bind(exam_id)
            .bind(score)
            .bind(ans_map.len() as i64)
            .bind(now)
            .bind(tok)
            .execute(&self.pool)
            .await
            .map_err(|e| e.to_string())?;
        }

        let sub_id: i64 = sqlx::query_scalar(
            "INSERT INTO submissions (exam_id, tenant_id, student_id, student_name, score, correct_count, total_mcq, answered_count, source, submitted_at_ms)
             VALUES ($1,COALESCE((SELECT e.tenant_id FROM exams e WHERE e.id = $1),'00000000-0000-4000-8000-000000000101'::uuid),$2,$3,$4,$5,$6,$7,$8,$9) RETURNING id",
        )
        .bind(exam_id)
        .bind(student_id)
        .bind(student_name)
        .bind(score)
        .bind(correct_count as i64)
        .bind(total_mcq as i64)
        .bind(ans_map.len() as i64)
        .bind(source)
        .bind(now)
        .fetch_one(&self.pool)
        .await
        .map_err(|e| e.to_string())?;

        Ok(SubmissionRecord {
            id: sub_id,
            exam_id: exam_id.to_string(),
            student_id: student_id.to_string(),
            student_name: student_name.to_string(),
            score,
            correct_count,
            total_mcq,
            answered_count: ans_map.len(),
            source: source.to_string(),
            submitted_at_ms: now,
        })
    }

    pub async fn save_answer_ai_grade(
        &self,
        exam_id: &str,
        student_id: &str,
        question_id: &str,
        grade: &EssayGradeResult,
    ) -> Result<(), String> {
        let grade_json = serde_json::to_string(grade).map_err(|e| e.to_string())?;
        sqlx::query(
            "UPDATE answers SET ai_score=$1, ai_grade_json=$2 WHERE exam_id=$3 AND student_id=$4 AND question_id=$5",
        )
        .bind(grade.score_0_to_100)
        .bind(grade_json)
        .bind(exam_id)
        .bind(student_id)
        .bind(question_id)
        .execute(&self.pool)
        .await
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub async fn get_answer_row(
        &self,
        exam_id: &str,
        student_id: &str,
        question_id: &str,
    ) -> Result<Option<(String, String, String)>, String> {
        let row = sqlx::query(
            "SELECT answer_value, answer_image_b64, ocr_text FROM answers WHERE exam_id=$1 AND student_id=$2 AND question_id=$3",
        )
        .bind(exam_id)
        .bind(student_id)
        .bind(question_id)
        .fetch_optional(&self.pool)
        .await
        .map_err(|e| e.to_string())?;
        Ok(row.map(|r| (r.get(0), r.get(1), r.get(2))))
    }

    pub async fn list_essay_answers(&self) -> Result<Vec<EssayAnswerDetail>, String> {
        let exams = self.list_exams().await?;
        let exam_map: HashMap<String, ExamRecord> =
            exams.into_iter().map(|e| (e.id.clone(), e)).collect();
        let users = self.list_users().await?;
        let user_names: HashMap<String, String> = users
            .into_iter()
            .map(|u| (u.user_code, u.full_name))
            .collect();

        let rows = sqlx::query(
            "SELECT exam_id, student_id, question_id, answer_value, answer_image_b64, ocr_text, ai_score, ai_grade_json, updated_at_ms
             FROM answers ORDER BY updated_at_ms DESC LIMIT 200",
        )
        .fetch_all(&self.pool)
        .await
        .map_err(|e| e.to_string())?;

        let mut out = Vec::new();
        for r in rows {
            let eid: String = r.get(0);
            let sid: String = r.get(1);
            let qid: String = r.get(2);
            let aval: String = r.get(3);
            let aimg: String = r.get(4);
            let ocr: String = r.get(5);
            let ai_score: Option<f32> = r.get(6);
            let ai_json: String = r.get(7);
            let ts: i64 = r.get(8);
            let Some(exam) = exam_map.get(&eid) else {
                continue;
            };
            let Some(q) = exam.questions.iter().find(|x| x.id == qid) else {
                continue;
            };
            if q.question_type != "essay" && q.question_type != "short_answer" {
                continue;
            }
            let ai_grade = if ai_json.is_empty() {
                None
            } else {
                serde_json::from_str(&ai_json).ok()
            };
            out.push(EssayAnswerDetail {
                exam_id: eid,
                student_name: user_names
                    .get(&sid)
                    .cloned()
                    .unwrap_or_else(|| format!("Peserta {sid}")),
                student_id: sid,
                question_id: qid,
                question_type: q.question_type.clone(),
                question_prompt: q.prompt.clone(),
                expected_answer: q.correct_answer.clone().unwrap_or_default(),
                rubric_keywords: q.rubric_keywords.clone(),
                max_score: q.max_score,
                answer_value: aval,
                answer_image_b64: aimg,
                ocr_text: ocr,
                ai_score,
                ai_grade,
                updated_at_ms: ts,
            });
        }
        Ok(out)
    }

    pub async fn list_submissions(&self) -> Result<Vec<SubmissionRecord>, String> {
        let rows = sqlx::query(
            "SELECT id, exam_id, student_id, student_name, score, correct_count, total_mcq, answered_count, source, submitted_at_ms
             FROM submissions ORDER BY submitted_at_ms DESC LIMIT 200",
        )
        .fetch_all(&self.pool)
        .await
        .map_err(|e| e.to_string())?;
        Ok(rows
            .into_iter()
            .map(|r| SubmissionRecord {
                id: r.get(0),
                exam_id: r.get(1),
                student_id: r.get(2),
                student_name: r.get(3),
                score: r.get(4),
                correct_count: r.get::<i64, _>(5).max(0) as u32,
                total_mcq: r.get::<i64, _>(6).max(0) as u32,
                answered_count: r.get::<i64, _>(7).max(0) as usize,
                source: r.get(8),
                submitted_at_ms: r.get(9),
            })
            .collect())
    }

    /// Computes proctor analytics: most common student violations, repeat offenders, and hardest questions.
    pub async fn get_violation_analytics(&self) -> Result<ViolationAnalytics, String> {
        let alerts = self.list_alerts().await?;
        let sessions = self.list_sessions().await?;
        let users = self.list_users().await?;

        let mut user_names: HashMap<String, String> = HashMap::new();
        for u in users {
            user_names.insert(u.user_code, u.full_name);
        }
        let mut session_lock: HashMap<String, String> = HashMap::new();
        for s in sessions {
            session_lock.insert(s.student_id, s.lock_status);
        }

        let mut critical_count = 0usize;
        let mut warn_count = 0usize;
        let mut info_count = 0usize;

        let mut evt_counts: HashMap<String, (usize, String, HashSet<String>)> = HashMap::new();
        let mut offender_map: HashMap<String, HashMap<String, usize>> = HashMap::new();

        for a in &alerts {
            match a.severity.as_str() {
                "CRITICAL" => critical_count += 1,
                "WARN" => warn_count += 1,
                _ => info_count += 1,
            }
            if a.event_type.starts_with("LOCKDOWN_UNLOCKED") {
                continue;
            }
            let entry = evt_counts
                .entry(a.event_type.clone())
                .or_insert_with(|| (0, a.severity.clone(), HashSet::new()));
            entry.0 += 1;
            entry.2.insert(a.student_id.clone());

            *offender_map
                .entry(a.student_id.clone())
                .or_default()
                .entry(a.event_type.clone())
                .or_insert(0) += 1;
        }

        let total_violation_events: usize = evt_counts.values().map(|v| v.0).sum();
        let mut by_event_type: Vec<ViolationStat> = evt_counts
            .into_iter()
            .map(|(evt, (count, sev, students))| ViolationStat {
                label_id: event_label_id(&evt).to_string(),
                percentage: if total_violation_events > 0 {
                    (count as f32 / total_violation_events as f32) * 100.0
                } else {
                    0.0
                },
                event_type: evt,
                count,
                affected_students: students.len(),
                severity: sev,
            })
            .collect();
        by_event_type.sort_by_key(|a| std::cmp::Reverse(a.count));

        let mut top_offenders: Vec<OffenderStat> = offender_map
            .into_iter()
            .map(|(sid, counts)| {
                let total: usize = counts.values().sum();
                let dominant = counts
                    .into_iter()
                    .max_by_key(|(_, c)| *c)
                    .map(|(k, _)| k)
                    .unwrap_or_default();
                OffenderStat {
                    student_name: user_names
                        .get(&sid)
                        .cloned()
                        .unwrap_or_else(|| format!("Peserta {sid}")),
                    lock_status: session_lock
                        .get(&sid)
                        .cloned()
                        .unwrap_or_else(|| "ACTIVE".to_string()),
                    student_id: sid,
                    total_violations: total,
                    dominant_event: dominant,
                }
            })
            .collect();
        top_offenders.sort_by_key(|a| std::cmp::Reverse(a.total_violations));
        top_offenders.truncate(10);

        let exams = self.list_exams().await?;
        let exam_map: HashMap<String, ExamRecord> =
            exams.into_iter().map(|e| (e.id.clone(), e)).collect();
        let ans_rows = sqlx::query("SELECT exam_id, question_id, answer_value FROM answers")
            .fetch_all(&self.pool)
            .await
            .map_err(|e| e.to_string())?;

        let mut q_stats: HashMap<(String, String), (usize, usize)> = HashMap::new();
        for r in ans_rows {
            let eid: String = r.get(0);
            let qid: String = r.get(1);
            let aval: String = r.get(2);
            let Some(exam) = exam_map.get(&eid) else {
                continue;
            };
            let Some(q) = exam.questions.iter().find(|x| x.id == qid) else {
                continue;
            };
            if q.question_type == "essay" {
                continue;
            }
            let Some(ref expected) = q.correct_answer else {
                continue;
            };
            if expected.trim().is_empty() {
                continue;
            }
            let entry = q_stats.entry((eid, qid)).or_insert((0, 0));
            entry.0 += 1;
            if !aval.trim().eq_ignore_ascii_case(expected.trim()) {
                entry.1 += 1;
            }
        }

        let mut hardest_questions: Vec<HardQuestionStat> = q_stats
            .into_iter()
            .map(|((eid, qid), (attempts, wrong))| {
                let preview = exam_map
                    .get(&eid)
                    .and_then(|e| e.questions.iter().find(|q| q.id == qid))
                    .map(|q| q.prompt.chars().take(70).collect::<String>())
                    .unwrap_or_default();
                HardQuestionStat {
                    exam_id: eid,
                    question_id: qid,
                    prompt_preview: preview,
                    total_attempts: attempts,
                    wrong_count: wrong,
                    wrong_rate_pct: if attempts > 0 {
                        (wrong as f32 / attempts as f32) * 100.0
                    } else {
                        0.0
                    },
                }
            })
            .collect();
        hardest_questions.sort_by(|a, b| b.wrong_rate_pct.total_cmp(&a.wrong_rate_pct));
        hardest_questions.truncate(10);

        Ok(ViolationAnalytics {
            total_alerts: alerts.len(),
            critical_count,
            warn_count,
            info_count,
            by_event_type,
            top_offenders,
            hardest_questions,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn test_db() -> ServerDb {
        let url = std::env::var("DATABASE_URL")
            .unwrap_or_else(|_| "postgres://postgres:test@localhost:5432/cbt".to_string());
        ServerDb::connect(&url)
            .await
            .expect("connect test postgres")
    }

    #[tokio::test]
    async fn seed_has_12_questions_and_analytics() {
        let db = test_db().await;
        let ex = db.find_exam_by_id("EX-2026-MTK-01").await.unwrap().unwrap();
        assert_eq!(ex.questions.len(), 12);
        let analytics = db.get_violation_analytics().await.unwrap();
        assert!(!analytics.by_event_type.is_empty());
        assert!(!analytics.top_offenders.is_empty());
    }

    #[tokio::test]
    async fn essay_and_mcq_grading_work() {
        let db = test_db().await;
        let answers = vec![
            IncomingAnswer {
                question_id: "q1".into(),
                answer_value: "B".into(),
                updated_at_ms: 1,
                answer_image_b64: None,
                ocr_text: None,
            },
            IncomingAnswer {
                question_id: "q5".into(),
                answer_value: "4".into(),
                updated_at_ms: 2,
                answer_image_b64: None,
                ocr_text: None,
            },
            IncomingAnswer {
                question_id: "q10".into(),
                answer_value: "beda konstan dan rasio konstan".into(),
                updated_at_ms: 3,
                answer_image_b64: None,
                ocr_text: Some("U_n = a+(n-1)b".into()),
            },
        ];
        let sub = db
            .save_answers_and_grade(
                "EX-2026-MTK-01",
                "202600124",
                "Siti",
                &answers,
                None,
                "TEST",
            )
            .await
            .unwrap();
        assert_eq!(sub.correct_count, 2);
        let essays = db.list_essay_answers().await.unwrap();
        assert!(essays
            .iter()
            .any(|e| e.student_id == "202600124" && e.question_id == "q10"));
    }
}
