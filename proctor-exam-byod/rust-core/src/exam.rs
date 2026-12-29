use aes_gcm::{
    aead::{Aead, KeyInit, Payload},
    Aes256Gcm, Nonce,
};
use base64::{engine::general_purpose::STANDARD as BASE64, Engine};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static LOCAL_NONCE_COUNTER: AtomicU64 = AtomicU64::new(1);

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
    #[serde(default)]
    pub number: usize,
    pub prompt: String,
    #[serde(default)]
    pub prompt_html: String,
    #[serde(default)]
    pub image_b64: String,
    #[serde(default)]
    pub math_latex: String,
    #[serde(default)]
    pub question_type: String,
    #[serde(default)]
    pub options: Vec<ExamOption>,
    #[serde(default)]
    pub allow_photo_answer: bool,
    #[serde(default)]
    pub technical_terms: Vec<TechnicalTerm>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExamChunkPayload {
    pub exam_id: String,
    pub chunk_index: usize,
    pub start: usize,
    pub end: usize,
    pub total_questions: usize,
    pub questions: Vec<ExamQuestion>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExamPackage {
    pub exam_id: String,
    pub title: String,
    pub duration_minutes: u32,
    pub questions: Vec<ExamQuestion>,
}

fn derive_key(secret: &str, salt: &str) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(secret.as_bytes());
    hasher.update(b":");
    hasher.update(salt.as_bytes());
    hasher.finalize().into()
}

/// Computes lowercase hex SHA-256 hash of a string.
pub fn sha256_hex(input: &str) -> String {
    let digest = Sha256::digest(input.as_bytes());
    let mut out = String::with_capacity(64);
    for b in digest {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

/// Verifies a manual supervisor token offline against the SHA-256 hash delivered by the server.
pub fn verify_supervisor_token(input_token: &str, expected_hash_hex: &str) -> bool {
    let trimmed_input = input_token.trim();
    let trimmed_expected = expected_hash_hex.trim().to_ascii_lowercase();
    if trimmed_input.is_empty() || trimmed_expected.len() != 64 {
        return false;
    }
    let computed = sha256_hex(trimmed_input);
    // Constant-time byte equality check
    let a = computed.as_bytes();
    let b = trimmed_expected.as_bytes();
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

/// Decrypts an AES-256-GCM exam payload downloaded in API Key Mode and validates its JSON schema.
pub fn decrypt_exam_payload(
    ciphertext_b64: &str,
    nonce_b64: &str,
    api_key: &str,
    salt: &str,
) -> Result<String, String> {
    let key_bytes = derive_key(api_key, salt);
    let cipher =
        Aes256Gcm::new_from_slice(&key_bytes).map_err(|e| format!("cipher init failed: {e}"))?;

    let nonce_bytes = BASE64
        .decode(nonce_b64.trim())
        .map_err(|e| format!("invalid base64 nonce: {e}"))?;
    if nonce_bytes.len() != 12 {
        return Err(format!(
            "invalid AES-GCM nonce length: {} (expected 12)",
            nonce_bytes.len()
        ));
    }

    let ciphertext = BASE64
        .decode(ciphertext_b64.trim())
        .map_err(|e| format!("invalid base64 ciphertext: {e}"))?;

    let plaintext = cipher
        .decrypt(Nonce::from_slice(&nonce_bytes), ciphertext.as_ref())
        .map_err(|_| {
            "AES-256-GCM decrypt failed (invalid api_key, salt, or corrupted payload)".to_string()
        })?;

    let json_str = String::from_utf8(plaintext)
        .map_err(|e| format!("decrypted exam JSON is not valid UTF-8: {e}"))?;

    // Validate payload matches ExamPackage structure before storing locally.
    let _: ExamPackage = serde_json::from_str(&json_str)
        .map_err(|e| format!("invalid exam package JSON schema: {e}"))?;

    Ok(json_str)
}

/// Decrypts an AES-256-GCM 5-question chunk payload and validates its JSON schema.
pub fn decrypt_exam_chunk(
    ciphertext_b64: &str,
    nonce_b64: &str,
    api_key: &str,
    salt: &str,
) -> Result<String, String> {
    let key_bytes = derive_key(api_key, salt);
    let cipher =
        Aes256Gcm::new_from_slice(&key_bytes).map_err(|e| format!("cipher init failed: {e}"))?;

    let nonce_bytes = BASE64
        .decode(nonce_b64.trim())
        .map_err(|e| format!("invalid base64 nonce: {e}"))?;
    if nonce_bytes.len() != 12 {
        return Err(format!(
            "invalid AES-GCM nonce length: {} (expected 12)",
            nonce_bytes.len()
        ));
    }

    let ciphertext = BASE64
        .decode(ciphertext_b64.trim())
        .map_err(|e| format!("invalid base64 ciphertext: {e}"))?;

    let plaintext = cipher
        .decrypt(Nonce::from_slice(&nonce_bytes), ciphertext.as_ref())
        .map_err(|_| "AES-256-GCM chunk decrypt failed".to_string())?;

    let json_str = String::from_utf8(plaintext)
        .map_err(|e| format!("decrypted chunk JSON is not valid UTF-8: {e}"))?;

    let _: ExamChunkPayload = serde_json::from_str(&json_str)
        .map_err(|e| format!("invalid exam chunk JSON schema: {e}"))?;

    Ok(json_str)
}

/// Decision D2 / T2: Decrypts an AES-256-GCM chunk using session-scoped HKDF DEK + AAD.
pub fn decrypt_exam_chunk_v2(
    ciphertext_b64: &str,
    nonce_b64: &str,
    aad_b64: &str,
    session_dek_b64: &str,
) -> Result<String, String> {
    let dek_bytes = BASE64
        .decode(session_dek_b64.trim())
        .map_err(|e| format!("invalid base64 session_dek: {e}"))?;
    if dek_bytes.len() != 32 {
        return Err(format!(
            "invalid session_dek length: {} (expected 32)",
            dek_bytes.len()
        ));
    }
    let nonce_bytes = BASE64
        .decode(nonce_b64.trim())
        .map_err(|e| format!("invalid base64 nonce: {e}"))?;
    if nonce_bytes.len() != 12 {
        return Err(format!(
            "invalid AES-GCM nonce length: {} (expected 12)",
            nonce_bytes.len()
        ));
    }
    let aad_bytes = BASE64
        .decode(aad_b64.trim())
        .map_err(|e| format!("invalid base64 aad: {e}"))?;
    let ciphertext = BASE64
        .decode(ciphertext_b64.trim())
        .map_err(|e| format!("invalid base64 ciphertext: {e}"))?;

    let cipher =
        Aes256Gcm::new_from_slice(&dek_bytes).map_err(|e| format!("cipher init failed: {e}"))?;
    let plaintext = cipher
        .decrypt(
            Nonce::from_slice(&nonce_bytes),
            Payload {
                msg: &ciphertext,
                aad: &aad_bytes,
            },
        )
        .map_err(|_| {
            "AES-256-GCM v2 chunk decrypt failed (AAD/DEK mismatch or tampered payload)".to_string()
        })?;

    let json_str = String::from_utf8(plaintext)
        .map_err(|e| format!("decrypted chunk JSON is not valid UTF-8: {e}"))?;

    let _: ExamChunkPayload = serde_json::from_str(&json_str)
        .map_err(|e| format!("invalid exam chunk JSON schema: {e}"))?;

    Ok(json_str)
}

/// Encrypts a validated exam JSON string for at-rest storage inside local SQLite.
/// Format returned: `<nonce_b64>:<ciphertext_b64>`.
pub fn encrypt_local_blob(plaintext: &str, secret: &str) -> Result<String, String> {
    let key_bytes = derive_key(secret, "proctor-local-sqlite-v1");
    let cipher = Aes256Gcm::new_from_slice(&key_bytes)
        .map_err(|e| format!("local cipher init failed: {e}"))?;

    let seq = LOCAL_NONCE_COUNTER.fetch_add(1, Ordering::Relaxed);
    let now_nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let mut nonce_hasher = Sha256::new();
    nonce_hasher.update(secret.as_bytes());
    nonce_hasher.update(seq.to_le_bytes());
    nonce_hasher.update(now_nanos.to_le_bytes());
    nonce_hasher.update(plaintext.len().to_le_bytes());
    let nonce_digest = nonce_hasher.finalize();
    let nonce_slice = &nonce_digest[..12];

    let ciphertext = cipher
        .encrypt(Nonce::from_slice(nonce_slice), plaintext.as_bytes())
        .map_err(|e| format!("local encrypt failed: {e}"))?;

    Ok(format!(
        "{}:{}",
        BASE64.encode(nonce_slice),
        BASE64.encode(ciphertext)
    ))
}

/// Decrypts an exam blob previously stored via `encrypt_local_blob`.
pub fn decrypt_local_blob(blob: &str, secret: &str) -> Result<String, String> {
    let (nonce_b64, ct_b64) = blob
        .split_once(':')
        .ok_or_else(|| "corrupted local encrypted blob format".to_string())?;
    let key_bytes = derive_key(secret, "proctor-local-sqlite-v1");
    let cipher = Aes256Gcm::new_from_slice(&key_bytes)
        .map_err(|e| format!("local cipher init failed: {e}"))?;

    let nonce_bytes = BASE64
        .decode(nonce_b64)
        .map_err(|e| format!("invalid local nonce: {e}"))?;
    if nonce_bytes.len() != 12 {
        return Err("invalid local nonce length".to_string());
    }
    let ciphertext = BASE64
        .decode(ct_b64)
        .map_err(|e| format!("invalid local ciphertext: {e}"))?;

    let plaintext = cipher
        .decrypt(Nonce::from_slice(&nonce_bytes), ciphertext.as_ref())
        .map_err(|_| "failed to decrypt local exam blob".to_string())?;

    String::from_utf8(plaintext).map_err(|e| format!("local exam blob utf8 error: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn supervisor_token_sha256_verification() {
        let token = "PROCTOR-2026-99";
        let hash = sha256_hex(token);
        assert!(verify_supervisor_token(token, &hash));
        assert!(verify_supervisor_token(
            "  PROCTOR-2026-99  ",
            &hash.to_uppercase()
        ));
        assert!(!verify_supervisor_token("WRONG", &hash));
        assert!(!verify_supervisor_token(token, "short"));
    }

    #[test]
    fn exam_aes_gcm_roundtrip() {
        let api_key = "sch_live_secret_key";
        let salt = "salt-abc-123";
        let sample_json = r#"{
            "exam_id": "EX-001",
            "title": "Matematika UAS",
            "duration_minutes": 90,
            "questions": [
                {
                    "id": "q1",
                    "prompt": "2 + 2 = ?",
                    "question_type": "multiple_choice",
                    "options": [
                        {"key": "A", "label": "3"},
                        {"key": "B", "label": "4"}
                    ]
                }
            ]
        }"#;

        let key = derive_key(api_key, salt);
        let cipher = Aes256Gcm::new_from_slice(&key).unwrap();
        let nonce_raw = [7u8; 12];
        let ct = cipher
            .encrypt(Nonce::from_slice(&nonce_raw), sample_json.as_bytes())
            .unwrap();

        let decrypted =
            decrypt_exam_payload(&BASE64.encode(ct), &BASE64.encode(nonce_raw), api_key, salt)
                .unwrap();
        let pkg: ExamPackage = serde_json::from_str(&decrypted).unwrap();
        assert_eq!(pkg.exam_id, "EX-001");
        assert_eq!(pkg.questions.len(), 1);

        let local_blob = encrypt_local_blob(&decrypted, api_key).unwrap();
        let restored = decrypt_local_blob(&local_blob, api_key).unwrap();
        assert_eq!(restored, decrypted);
        assert!(decrypt_local_blob(&local_blob, "wrong_key").is_err());
    }

    #[test]
    fn chunk_v2_aad_roundtrip_and_tamper_rejected() {
        let dek = [42u8; 32];
        let nonce_raw = [9u8; 12];
        let aad = b"EX-2026-MTK-01:0:sess-123";
        let payload = r#"{
            "exam_id": "EX-2026-MTK-01",
            "chunk_index": 0,
            "start": 1,
            "end": 1,
            "total_questions": 1,
            "questions": [
                {
                    "id": "q1",
                    "number": 1,
                    "prompt": "What is voltage?",
                    "question_type": "short_answer",
                    "technical_terms": [{"term_en": "voltage", "term_id": "tegangan"}]
                }
            ]
        }"#;

        let cipher = Aes256Gcm::new_from_slice(&dek).unwrap();
        let ct = cipher
            .encrypt(
                Nonce::from_slice(&nonce_raw),
                Payload {
                    msg: payload.as_bytes(),
                    aad,
                },
            )
            .unwrap();

        let dek_b64 = BASE64.encode(dek);
        let nonce_b64 = BASE64.encode(nonce_raw);
        let aad_b64 = BASE64.encode(aad);
        let ct_b64 = BASE64.encode(&ct);

        let ok = decrypt_exam_chunk_v2(&ct_b64, &nonce_b64, &aad_b64, &dek_b64).unwrap();
        let parsed: ExamChunkPayload = serde_json::from_str(&ok).unwrap();
        assert_eq!(parsed.questions[0].technical_terms[0].term_id, "tegangan");

        // AAD mismatch must fail
        let wrong_aad = BASE64.encode(b"EX-WRONG:0:sess-123");
        assert!(decrypt_exam_chunk_v2(&ct_b64, &nonce_b64, &wrong_aad, &dek_b64).is_err());

        // Ciphertext tamper must fail
        let mut tampered = ct.clone();
        tampered[0] ^= 0xFF;
        assert!(
            decrypt_exam_chunk_v2(&BASE64.encode(&tampered), &nonce_b64, &aad_b64, &dek_b64)
                .is_err()
        );
    }
}
