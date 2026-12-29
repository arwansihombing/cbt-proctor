use crate::face::decode_base64_image_bytes;
use crate::models::{EssayGradeResult, ExamQuestion, OcrResult};
use serde_json::{json, Value};
use std::collections::HashSet;

fn detect_mime(input: &str) -> &'static str {
    let lower = input.trim().to_ascii_lowercase();
    if lower.starts_with("data:image/png") {
        "image/png"
    } else if lower.starts_with("data:image/webp") {
        "image/webp"
    } else {
        "image/jpeg"
    }
}

fn strip_data_uri(input: &str) -> String {
    let trimmed = input.trim();
    if let Some((_, rest)) = trimmed.split_once(";base64,") {
        rest.trim().to_string()
    } else {
        trimmed.to_string()
    }
}

/// Multimodal educational OCR using Gemini 2.5 Flash for handwritten Math (LaTeX),
/// Physics/Chemistry symbols, Music notation (ABC/clefs/accidentals/solfège), and prose.
/// Falls back cleanly when no Gemini API key is configured.
pub fn run_educational_ocr(
    image_b64: &str,
    subject_hint: &str,
    question_prompt: &str,
    gemini_api_key: Option<&str>,
) -> Result<OcrResult, String> {
    let raw_bytes = decode_base64_image_bytes(image_b64)?;
    // Validate image decodes cleanly
    image::load_from_memory(&raw_bytes)
        .map_err(|e| format!("Gambar jawaban tidak valid (gunakan JPG/PNG/WebP): {e}"))?;

    let api_key = gemini_api_key.map(|s| s.trim()).filter(|s| !s.is_empty());
    let Some(key) = api_key else {
        return Ok(OcrResult {
            ocr_text: String::new(),
            latex_formulas: vec![],
            music_notation: String::new(),
            detected_symbols: vec![],
            confidence: 0.0,
            engine: "OFFLINE_IMAGE_ATTACHED".to_string(),
            note: "Foto jawaban berhasil divalidasi & disimpan. Isi GEMINI_API_KEY di menu Sekolah & API Key untuk OCR otomatis rumus matematika, notasi musik, dan simbol pendidikan.".to_string(),
        });
    };

    let mime = detect_mime(image_b64);
    let pure_b64 = strip_data_uri(image_b64);
    let prompt = format!(
        "Kamu adalah mesin OCR pendidikan spesialis tulisan tangan.\n\
         Mata pelajaran/konteks: '{subject_hint}'.\n\
         Soal terkait: '{question_prompt}'.\n\
         Transkripsi seluruh isi foto jawaban siswa dengan presisi tinggi:\n\
         - Rumus matematika/fisika/kimia -> LaTeX valid (misal \\frac{{a}}{{b}}, \\int, \\sum, \\sqrt{{x}}, H_2O \\rightarrow).\n\
         - Notasi musik -> tulis dalam notasi ABC atau teks solfège/clef/kres/mol (♯, ♭, ♮, 𝄞, ♩, ♪, ♫).\n\
         - Simbol khusus pendidikan (Greek α β θ Δ λ, panah reaksi ⇌, logika ∀ ∃ ∈ ⇒) -> sertakan di detected_symbols.\n\
         Kembalikan HANYA JSON valid tanpa markdown dengan skema:\n\
         {{\"ocr_text\":\"transkripsi lengkap\",\"latex_formulas\":[\"...\"],\"music_notation\":\"\",\"detected_symbols\":[\"...\"],\"confidence\":0.92}}"
    );

    let url = format!(
        "https://generativelanguage.googleapis.com/v1beta/models/gemini-2.5-flash:generateContent?key={key}"
    );
    let body = json!({
        "contents": [{
            "parts": [
                { "text": prompt },
                { "inlineData": { "mimeType": mime, "data": pure_b64 } }
            ]
        }],
        "generationConfig": { "responseMimeType": "application/json" }
    });

    let resp = ureq::post(&url)
        .set("Content-Type", "application/json")
        .send_json(body)
        .map_err(|e| format!("Gemini OCR API error: {e}"))?;
    let val: Value = resp
        .into_json()
        .map_err(|e| format!("OCR JSON parse error: {e}"))?;
    let text = val
        .pointer("/candidates/0/content/parts/0/text")
        .and_then(|v| v.as_str())
        .ok_or_else(|| "Respons Gemini OCR kosong".to_string())?;
    let parsed: Value =
        serde_json::from_str(text).map_err(|e| format!("Format JSON OCR tidak valid: {e}"))?;

    Ok(OcrResult {
        ocr_text: parsed
            .get("ocr_text")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
        latex_formulas: parsed
            .get("latex_formulas")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|x| x.as_str().map(|s| s.to_string()))
                    .collect()
            })
            .unwrap_or_default(),
        music_notation: parsed
            .get("music_notation")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
        detected_symbols: parsed
            .get("detected_symbols")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|x| x.as_str().map(|s| s.to_string()))
                    .collect()
            })
            .unwrap_or_default(),
        confidence: parsed
            .get("confidence")
            .and_then(|v| v.as_f64())
            .unwrap_or(0.85) as f32,
        engine: "GEMINI_2.5_FLASH_OCR".to_string(),
        note: "Transkripsi OCR selesai (matematika/simbol/musik).".to_string(),
    })
}

/// Essay AI Grading with probability/core-point proximity method:
/// (kemungkinan jawaban tepat -> pokok soal -> jawaban seharusnya -> kedekatan hasil).
#[allow(clippy::too_many_arguments)]
pub fn grade_essay(
    question_prompt: &str,
    expected_answer: &str,
    rubric_keywords: &[String],
    max_score: f32,
    student_text: &str,
    ocr_text: &str,
    answer_image_b64: Option<&str>,
    gemini_api_key: Option<&str>,
) -> Result<EssayGradeResult, String> {
    let combined_student = if ocr_text.trim().is_empty() {
        student_text.trim().to_string()
    } else if student_text.trim().is_empty() {
        ocr_text.trim().to_string()
    } else {
        format!(
            "{}\n[Transkripsi OCR Foto]: {}",
            student_text.trim(),
            ocr_text.trim()
        )
    };

    let api_key = gemini_api_key.map(|s| s.trim()).filter(|s| !s.is_empty());
    if let Some(key) = api_key {
        let rubric_str = if rubric_keywords.is_empty() {
            "(tentukan pokok soal utama secara otomatis)".to_string()
        } else {
            rubric_keywords.join(", ")
        };
        let prompt = format!(
            "Kamu adalah asisten koreksi essay/uraian CBT yang sangat teliti.\n\
             Gunakan metode evaluasi kemungkinan jawaban tepat ke pokok soal, dibandingkan dengan jawaban yang seharusnya dan seberapa dekat hasil siswa.\n\n\
             SOAL:\n{question_prompt}\n\n\
             JAWABAN REFERENSI / SEHARUSNYA:\n{expected_answer}\n\n\
             POIN POKOK / KATA KUNCI RUBRIK:\n{rubric_str}\n\n\
             JAWABAN SISWA (teks + OCR):\n{combined_student}\n\n\
             Skala skor maksimum soal: {max_score}.\n\
             Kembalikan HANYA JSON valid tanpa markdown dengan format:\n\
             {{\"score_0_to_100\":85.0,\"probability_correct\":0.85,\"verdict\":\"TEPAT|MENDEKATI_TEPAT|PARSIAL|KURANG_TEPAT\",\"core_points_matched\":[\"...\"],\"core_points_missing\":[\"...\"],\"expected_summary\":\"ringkasan jawaban seharusnya\",\"feedback_id\":\"umpan balik singkat konstruktif dalam Bahasa Indonesia\"}}"
        );

        let mut parts = vec![json!({ "text": prompt })];
        if let Some(img) = answer_image_b64 {
            if !img.trim().is_empty() && decode_base64_image_bytes(img).is_ok() {
                parts.push(json!({
                    "inlineData": {
                        "mimeType": detect_mime(img),
                        "data": strip_data_uri(img)
                    }
                }));
            }
        }

        let url = format!(
            "https://generativelanguage.googleapis.com/v1beta/models/gemini-2.5-flash:generateContent?key={key}"
        );
        let body = json!({
            "contents": [{ "parts": parts }],
            "generationConfig": { "responseMimeType": "application/json" }
        });

        match ureq::post(&url)
            .set("Content-Type", "application/json")
            .send_json(body)
        {
            Ok(resp) => {
                if let Ok(val) = resp.into_json::<Value>() {
                    if let Some(text) = val
                        .pointer("/candidates/0/content/parts/0/text")
                        .and_then(|v| v.as_str())
                    {
                        if let Ok(parsed) = serde_json::from_str::<Value>(text) {
                            let score_100 = parsed
                                .get("score_0_to_100")
                                .and_then(|v| v.as_f64())
                                .unwrap_or(0.0)
                                .clamp(0.0, 100.0)
                                as f32;
                            let prob = parsed
                                .get("probability_correct")
                                .and_then(|v| v.as_f64())
                                .unwrap_or((score_100 / 100.0) as f64)
                                .clamp(0.0, 1.0) as f32;
                            let verdict = parsed
                                .get("verdict")
                                .and_then(|v| v.as_str())
                                .unwrap_or_else(|| verdict_from_prob(prob))
                                .to_string();
                            let matched = parse_str_array(parsed.get("core_points_matched"));
                            let missing = parse_str_array(parsed.get("core_points_missing"));
                            let expected_summary = parsed
                                .get("expected_summary")
                                .and_then(|v| v.as_str())
                                .unwrap_or(expected_answer)
                                .to_string();
                            let feedback_id = parsed
                                .get("feedback_id")
                                .and_then(|v| v.as_str())
                                .unwrap_or("Penilaian selesai dengan Gemini AI.")
                                .to_string();
                            let prompt_tokens = val
                                .pointer("/usageMetadata/promptTokenCount")
                                .and_then(|v| v.as_u64())
                                .unwrap_or(0);
                            let completion_tokens = val
                                .pointer("/usageMetadata/candidatesTokenCount")
                                .and_then(|v| v.as_u64())
                                .unwrap_or(0);
                            eprintln!(
                                "[ai.grade] model=gemini-2.5-flash grading_source=gemini prompt_tokens={prompt_tokens} completion_tokens={completion_tokens}"
                            );
                            return Ok(EssayGradeResult {
                                score_0_to_100: score_100,
                                weighted_score: (score_100 / 100.0) * max_score,
                                max_score,
                                probability_correct: prob,
                                verdict,
                                core_points_matched: matched,
                                core_points_missing: missing,
                                expected_summary,
                                feedback_id,
                                engine: "GEMINI_2.5_FLASH".to_string(),
                                grading_source: "gemini".to_string(),
                            });
                        }
                    }
                }
            }
            Err(_) => {
                // Fall through cleanly to local fallback if Gemini API call fails transiently
            }
        }
    }

    Ok(grade_essay_local_fallback(
        expected_answer,
        rubric_keywords,
        max_score,
        &combined_student,
    ))
}

fn verdict_from_prob(p: f32) -> &'static str {
    if p >= 0.85 {
        "TEPAT"
    } else if p >= 0.65 {
        "MENDEKATI_TEPAT"
    } else if p >= 0.35 {
        "PARSIAL"
    } else {
        "KURANG_TEPAT"
    }
}

fn parse_str_array(val: Option<&Value>) -> Vec<String> {
    val.and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|x| x.as_str().map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_default()
}

fn tokenize(s: &str) -> HashSet<String> {
    s.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.len() >= 2)
        .map(|w| w.to_string())
        .collect()
}

/// Deterministic offline Rust proximity grader (pokok kata kunci + Jaccard kemiripan + rumus/angka).
pub fn grade_essay_local_fallback(
    expected_answer: &str,
    rubric_keywords: &[String],
    max_score: f32,
    student_combined: &str,
) -> EssayGradeResult {
    let student_lc = student_combined.to_lowercase();
    let expected_tokens = tokenize(expected_answer);
    let student_tokens = tokenize(student_combined);

    let mut matched = Vec::new();
    let mut missing = Vec::new();

    if !rubric_keywords.is_empty() {
        for kw in rubric_keywords {
            let kw_lc = kw.trim().to_lowercase();
            if kw_lc.is_empty() {
                continue;
            }
            if student_lc.contains(&kw_lc) {
                matched.push(kw.trim().to_string());
            } else {
                missing.push(kw.trim().to_string());
            }
        }
    }

    let rubric_ratio = if matched.len() + missing.len() > 0 {
        matched.len() as f32 / (matched.len() + missing.len()) as f32
    } else {
        0.0
    };

    let jaccard = if expected_tokens.is_empty() || student_tokens.is_empty() {
        0.0
    } else {
        let inter = expected_tokens.intersection(&student_tokens).count() as f32;
        let union = expected_tokens.union(&student_tokens).count() as f32;
        if union > 0.0 {
            inter / union
        } else {
            0.0
        }
    };

    let prob = if student_combined.trim().is_empty() {
        0.0
    } else if !rubric_keywords.is_empty() {
        (0.70 * rubric_ratio + 0.30 * jaccard.min(1.0)).clamp(0.0, 1.0)
    } else {
        (jaccard * 1.4).clamp(0.0, 1.0)
    };

    let score_100 = (prob * 100.0).round();
    let verdict = verdict_from_prob(prob).to_string();
    let feedback_id = match verdict.as_str() {
        "TEPAT" => "Jawaban sudah sangat dekat dan mencakup pokok soal yang diharapkan.",
        "MENDEKATI_TEPAT" => "Jawaban mendekati tepat, masih ada beberapa poin pendukung yang bisa dilengkapi.",
        "PARSIAL" => "Jawaban baru mencakup sebagian pokok soal. Periksa kembali poin yang belum muncul.",
        _ => "Jawaban belum mengarah ke pokok soal yang seharusnya. Perlu peninjauan pengajar atau kunci Gemini AI.",
    }
    .to_string();

    EssayGradeResult {
        score_0_to_100: score_100,
        weighted_score: (score_100 / 100.0) * max_score,
        max_score,
        probability_correct: prob,
        verdict,
        core_points_matched: matched,
        core_points_missing: missing,
        expected_summary: expected_answer.to_string(),
        feedback_id,
        engine: "LOCAL_PROXIMITY_FALLBACK".to_string(),
        grading_source: "local_fallback".to_string(),
    }
}

/// Calls Gemini 2.5 Flash to generate mixed CBT questions (MCQ, short answer, essay).
pub fn generate_questions_with_gemini(
    api_key: &str,
    topic: &str,
    level: &str,
    count: usize,
) -> Result<Vec<ExamQuestion>, String> {
    let clamped = count.clamp(1, 10);
    let prompt = format!(
        "Buat {clamped} soal ujian CBT dalam bahasa Indonesia tentang topik '{topic}' tingkat '{level}'. \
         Campurkan tipe 'multiple_choice', 'short_answer', dan 'essay' (dengan allow_photo_answer=true untuk essay matematika/sains/musik). \
         Keluarkan HANYA JSON array valid tanpa markdown dengan format:\n\
         [{{\"id\":\"q1\",\"prompt\":\"...\",\"prompt_html\":\"...\",\"math_latex\":\"\",\"question_type\":\"multiple_choice\",\"options\":[{{\"key\":\"A\",\"label\":\"...\"}},{{\"key\":\"B\",\"label\":\"...\"}},{{\"key\":\"C\",\"label\":\"...\"}},{{\"key\":\"D\",\"label\":\"...\"}}],\"correct_answer\":\"A\",\"rubric_keywords\":[\"...\"],\"max_score\":10,\"allow_photo_answer\":false}}]"
    );

    let url = format!(
        "https://generativelanguage.googleapis.com/v1beta/models/gemini-2.5-flash:generateContent?key={api_key}"
    );
    let body = json!({
        "contents": [{ "parts": [{ "text": prompt }] }],
        "generationConfig": { "responseMimeType": "application/json" }
    });

    let resp = ureq::post(&url)
        .set("Content-Type", "application/json")
        .send_json(body)
        .map_err(|e| format!("Gemini API error: {e}"))?;
    let val: Value = resp
        .into_json()
        .map_err(|e| format!("JSON parse error: {e}"))?;
    let text = val
        .pointer("/candidates/0/content/parts/0/text")
        .and_then(|v| v.as_str())
        .ok_or_else(|| "Respons Gemini tidak mengandung teks soal".to_string())?;
    serde_json::from_str(text).map_err(|e| format!("Format soal Gemini tidak valid: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_essay_grader_scores_core_points_and_proximity() {
        let rubric = vec![
            "beda konstan".to_string(),
            "rasio konstan".to_string(),
            "penjumlahan".to_string(),
            "perkalian".to_string(),
        ];
        let expected = "Barisan aritmetika memiliki beda konstan (penjumlahan), sedangkan geometri memiliki rasio konstan (perkalian).";
        let good = grade_essay_local_fallback(
            expected,
            &rubric,
            20.0,
            "Barisan aritmetika memakai beda konstan dengan penjumlahan, sementara geometri memakai rasio konstan dengan perkalian.",
        );
        assert!(good.probability_correct >= 0.85);
        assert_eq!(good.verdict, "TEPAT");
        assert_eq!(good.core_points_matched.len(), 4);
        assert!(good.core_points_missing.is_empty());

        let poor =
            grade_essay_local_fallback(expected, &rubric, 20.0, "Saya tidak tahu jawabannya.");
        assert!(poor.probability_correct < 0.35);
        assert_eq!(poor.verdict, "KURANG_TEPAT");
    }
}
