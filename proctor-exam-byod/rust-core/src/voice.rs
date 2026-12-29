use serde::{Deserialize, Serialize};
use strsim::normalized_levenshtein;

/// Exact Indonesian confession phrase required to unlock Layer 1 of violation lockdown.
pub const CONFESSION_PHRASE: &str =
    "Maaf saya tadi melakukan kecurangan, jika saya melakukan kecurangan lagi maka saya siap untuk dianulir.";

/// English confession phrase for bilingual exams (`language = "en"`).
pub const CONFESSION_PHRASE_EN: &str =
    "I apologize for cheating earlier, if I cheat again I am ready to be disqualified.";

/// Default fuzzy similarity threshold (~78%) using normalized Levenshtein distance.
pub const DEFAULT_VOICE_THRESHOLD: f64 = 0.78;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct VoiceVerifyResult {
    pub matched: bool,
    pub similarity: f64,
    pub threshold: f64,
    pub normalized_input: String,
    pub expected: String,
}

/// Normalizes Indonesian ASR output: lowercase, strips punctuation, collapses whitespace.
pub fn normalize_indonesian_text(input: &str) -> String {
    let mut cleaned = String::with_capacity(input.len());
    let mut last_was_space = true;

    for ch in input.chars() {
        if ch.is_alphanumeric() {
            for lc in ch.to_lowercase() {
                cleaned.push(lc);
            }
            last_was_space = false;
        } else if !last_was_space {
            cleaned.push(' ');
            last_was_space = true;
        }
    }

    cleaned.trim().to_string()
}

/// Validates a spoken confession transcript against `CONFESSION_PHRASE`.
pub fn verify_confession(spoken_text: &str, threshold: Option<f64>) -> VoiceVerifyResult {
    verify_confession_lang(spoken_text, "id", threshold)
}

/// Validates a spoken confession transcript against the Indonesian or English phrase.
pub fn verify_confession_lang(
    spoken_text: &str,
    lang: &str,
    threshold: Option<f64>,
) -> VoiceVerifyResult {
    let eff_threshold = threshold
        .filter(|t| t.is_finite() && *t > 0.0 && *t <= 1.0)
        .unwrap_or(DEFAULT_VOICE_THRESHOLD);
    let expected_phrase = if lang.eq_ignore_ascii_case("en") {
        CONFESSION_PHRASE_EN
    } else {
        CONFESSION_PHRASE
    };

    let norm_input = normalize_indonesian_text(spoken_text);
    let norm_expected = normalize_indonesian_text(expected_phrase);

    let similarity = if norm_input.is_empty() {
        0.0
    } else {
        normalized_levenshtein(&norm_input, &norm_expected)
    };

    VoiceVerifyResult {
        matched: similarity >= eff_threshold,
        similarity,
        threshold: eff_threshold,
        normalized_input: norm_input,
        expected: expected_phrase.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_phrase_passes_with_full_score() {
        let res = verify_confession(CONFESSION_PHRASE, None);
        assert!(res.matched);
        assert!((res.similarity - 1.0).abs() < 1e-6);
    }

    #[test]
    fn minor_asr_typos_still_pass() {
        let noisy =
            "maaf saya tadi melakuin kecurangan jika saya melakukan kecurangan lagi maka saya siap di anulir";
        let res = verify_confession(noisy, None);
        assert!(
            res.matched,
            "expected match, got similarity={}",
            res.similarity
        );
        assert!(res.similarity >= DEFAULT_VOICE_THRESHOLD);
    }

    #[test]
    fn unrelated_or_empty_phrase_fails() {
        assert!(!verify_confession("", None).matched);
        let wrong = "halo saya ingin membuka ujian sekarang juga tanpa pengakuan";
        let res = verify_confession(wrong, None);
        assert!(!res.matched);
        assert!(res.similarity < 0.5);
    }

    #[test]
    fn english_confession_phrase_supported() {
        let res = verify_confession_lang(CONFESSION_PHRASE_EN, "en", None);
        assert!(res.matched);
        assert!((res.similarity - 1.0).abs() < 1e-6);
    }
}
