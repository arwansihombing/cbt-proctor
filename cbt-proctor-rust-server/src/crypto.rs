use aes_gcm::{
    aead::{Aead, KeyInit, Payload},
    Aes256Gcm, Nonce,
};
use base64::{engine::general_purpose::STANDARD as BASE64, Engine};
use hkdf::Hkdf;
use rand::RngCore;
use sha2::{Digest, Sha256};

/// Loads a 32-byte KEK from an environment variable (accepts 64-char hex or base64 or passphrase).
/// In dev/test without the env var set, derives a deterministic placeholder so local tests pass.
/// NEVER logs key material.
pub fn load_kek(env_name: &str) -> [u8; 32] {
    if let Ok(raw) = std::env::var(env_name) {
        let trimmed = raw.trim();
        if !trimmed.is_empty() {
            if let Ok(bytes) = hex::decode(trimmed) {
                if bytes.len() == 32 {
                    let mut out = [0u8; 32];
                    out.copy_from_slice(&bytes);
                    return out;
                }
            }
            if let Ok(bytes) = BASE64.decode(trimmed) {
                if bytes.len() == 32 {
                    let mut out = [0u8; 32];
                    out.copy_from_slice(&bytes);
                    return out;
                }
            }
            return Sha256::digest(trimmed.as_bytes()).into();
        }
    }
    let fallback = format!("cbt-dev-only-insecure-default::{env_name}");
    Sha256::digest(fallback.as_bytes()).into()
}

pub fn generate_dek() -> [u8; 32] {
    let mut dek = [0u8; 32];
    rand::thread_rng().fill_bytes(&mut dek);
    dek
}

/// Wraps a 32-byte DEK using AES-256-GCM under KEK. Format: `nonce(12) || ciphertext+tag`.
pub fn wrap_dek(kek: &[u8; 32], dek: &[u8; 32]) -> Result<Vec<u8>, String> {
    let cipher = Aes256Gcm::new_from_slice(kek).map_err(|e| format!("kek init failed: {e}"))?;
    let mut nonce_raw = [0u8; 12];
    rand::thread_rng().fill_bytes(&mut nonce_raw);
    let ct = cipher
        .encrypt(Nonce::from_slice(&nonce_raw), dek.as_slice())
        .map_err(|e| format!("wrap_dek failed: {e}"))?;
    let mut out = Vec::with_capacity(12 + ct.len());
    out.extend_from_slice(&nonce_raw);
    out.extend_from_slice(&ct);
    Ok(out)
}

/// Unwraps a 32-byte DEK from `nonce(12) || ciphertext+tag`.
pub fn unwrap_dek(kek: &[u8; 32], blob: &[u8]) -> Result<[u8; 32], String> {
    if blob.len() < 12 + 16 + 32 {
        return Err("wrapped DEK blob too short".to_string());
    }
    let cipher = Aes256Gcm::new_from_slice(kek).map_err(|e| format!("kek init failed: {e}"))?;
    let (nonce_raw, ct) = blob.split_at(12);
    let plain = cipher
        .decrypt(Nonce::from_slice(nonce_raw), ct)
        .map_err(|_| "unwrap_dek failed".to_string())?;
    if plain.len() != 32 {
        return Err("unwrapped DEK has invalid length".to_string());
    }
    let mut dek = [0u8; 32];
    dek.copy_from_slice(&plain);
    Ok(dek)
}

/// Encrypts arbitrary bytes (e.g. face metrics, webhook secrets, AI keys) with AES-256-GCM under KEK.
#[allow(dead_code)]
pub fn encrypt_with_kek(kek: &[u8; 32], plaintext: &[u8]) -> Result<Vec<u8>, String> {
    let cipher = Aes256Gcm::new_from_slice(kek).map_err(|e| format!("kek init failed: {e}"))?;
    let mut nonce_raw = [0u8; 12];
    rand::thread_rng().fill_bytes(&mut nonce_raw);
    let ct = cipher
        .encrypt(Nonce::from_slice(&nonce_raw), plaintext)
        .map_err(|e| format!("encrypt_with_kek failed: {e}"))?;
    let mut out = Vec::with_capacity(12 + ct.len());
    out.extend_from_slice(&nonce_raw);
    out.extend_from_slice(&ct);
    Ok(out)
}

/// Decrypts bytes encrypted with `encrypt_with_kek`.
#[allow(dead_code)]
pub fn decrypt_with_kek(kek: &[u8; 32], blob: &[u8]) -> Result<Vec<u8>, String> {
    if blob.len() < 12 + 16 {
        return Err("encrypted blob too short".to_string());
    }
    let cipher = Aes256Gcm::new_from_slice(kek).map_err(|e| format!("kek init failed: {e}"))?;
    let (nonce_raw, ct) = blob.split_at(12);
    cipher
        .decrypt(Nonce::from_slice(nonce_raw), ct)
        .map_err(|_| "decrypt_with_kek failed".to_string())
}

/// Decision D2: `session_dek = HKDF-SHA256(ikm=exam_dek, salt=session_id, info="chunk-v1")`.
pub fn derive_session_dek(exam_dek: &[u8; 32], session_id: &str) -> [u8; 32] {
    let hk = Hkdf::<Sha256>::new(Some(session_id.as_bytes()), exam_dek);
    let mut okm = [0u8; 32];
    hk.expand(b"chunk-v1", &mut okm)
        .expect("32 bytes is valid HKDF-SHA256 output length");
    okm
}

/// Encrypts a chunk JSON payload using `session_dek` and AAD (`{exam_id}:{chunk_index}:{session_id}`).
/// Returns `(ciphertext_b64, nonce_b64)`.
pub fn encrypt_chunk_v2(
    session_dek: &[u8; 32],
    plaintext_json: &str,
    aad: &[u8],
) -> Result<(String, String), String> {
    let cipher =
        Aes256Gcm::new_from_slice(session_dek).map_err(|e| format!("cipher init failed: {e}"))?;
    let mut nonce_raw = [0u8; 12];
    rand::thread_rng().fill_bytes(&mut nonce_raw);
    let payload = Payload {
        msg: plaintext_json.as_bytes(),
        aad,
    };
    let ct = cipher
        .encrypt(Nonce::from_slice(&nonce_raw), payload)
        .map_err(|e| format!("chunk encrypt failed: {e}"))?;
    Ok((BASE64.encode(ct), BASE64.encode(nonce_raw)))
}

#[allow(dead_code)]
pub fn decrypt_chunk_v2(
    session_dek: &[u8; 32],
    ciphertext_b64: &str,
    nonce_b64: &str,
    aad: &[u8],
) -> Result<String, String> {
    let cipher =
        Aes256Gcm::new_from_slice(session_dek).map_err(|e| format!("cipher init failed: {e}"))?;
    let nonce_bytes = BASE64
        .decode(nonce_b64.trim())
        .map_err(|e| format!("invalid nonce base64: {e}"))?;
    if nonce_bytes.len() != 12 {
        return Err("invalid nonce length (expected 12)".to_string());
    }
    let ct = BASE64
        .decode(ciphertext_b64.trim())
        .map_err(|e| format!("invalid ciphertext base64: {e}"))?;
    let payload = Payload { msg: &ct, aad };
    let plain = cipher
        .decrypt(Nonce::from_slice(&nonce_bytes), payload)
        .map_err(|_| "chunk AES-256-GCM decrypt/AAD check failed".to_string())?;
    String::from_utf8(plain).map_err(|e| format!("utf8 decode failed: {e}"))
}

/// Legacy key derivation kept for backwards compatibility with v1.0 APK package endpoint.
pub fn derive_exam_key(api_key: &str, salt: &str) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(api_key.as_bytes());
    hasher.update(b":");
    hasher.update(salt.as_bytes());
    hasher.finalize().into()
}

/// Computes lowercase 64-character hex SHA-256 hash (matches `verify_supervisor_token` in APK).
pub fn sha256_hex(input: &str) -> String {
    let digest = Sha256::digest(input.as_bytes());
    let mut out = String::with_capacity(64);
    for b in digest {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

/// Constant-time string comparison for API keys & supervisor tokens.
pub fn constant_time_eq(a: &str, b: &str) -> bool {
    let ab = a.as_bytes();
    let bb = b.as_bytes();
    if ab.len() != bb.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in ab.iter().zip(bb.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

pub fn encrypt_exam_package(
    plaintext_json: &str,
    api_key: &str,
    salt: &str,
) -> Result<(String, String), String> {
    let key = derive_exam_key(api_key, salt);
    let cipher = Aes256Gcm::new_from_slice(&key).map_err(|e| format!("cipher init failed: {e}"))?;

    let mut nonce_raw = [0u8; 12];
    rand::thread_rng().fill_bytes(&mut nonce_raw);

    let ciphertext = cipher
        .encrypt(Nonce::from_slice(&nonce_raw), plaintext_json.as_bytes())
        .map_err(|e| format!("encrypt failed: {e}"))?;

    Ok((BASE64.encode(ciphertext), BASE64.encode(nonce_raw)))
}

#[allow(dead_code)]
pub fn decrypt_exam_package(
    ciphertext_b64: &str,
    nonce_b64: &str,
    api_key: &str,
    salt: &str,
) -> Result<String, String> {
    let key = derive_exam_key(api_key, salt);
    let cipher = Aes256Gcm::new_from_slice(&key).map_err(|e| format!("cipher init failed: {e}"))?;

    let nonce_bytes = BASE64
        .decode(nonce_b64.trim())
        .map_err(|e| format!("invalid nonce base64: {e}"))?;
    if nonce_bytes.len() != 12 {
        return Err("invalid nonce length (expected 12)".to_string());
    }
    let ciphertext = BASE64
        .decode(ciphertext_b64.trim())
        .map_err(|e| format!("invalid ciphertext base64: {e}"))?;

    let plaintext = cipher
        .decrypt(Nonce::from_slice(&nonce_bytes), ciphertext.as_ref())
        .map_err(|_| "AES-256-GCM decrypt failed".to_string())?;

    String::from_utf8(plaintext).map_err(|e| format!("utf8 decode failed: {e}"))
}

pub fn generate_random_hex(byte_len: usize) -> String {
    let mut buf = vec![0u8; byte_len];
    rand::thread_rng().fill_bytes(&mut buf);
    hex::encode(buf)
}

pub fn generate_api_key(school_slug: &str) -> String {
    let slug: String = school_slug
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .take(8)
        .collect::<String>()
        .to_ascii_lowercase();
    let prefix = if slug.is_empty() { "school" } else { &slug };
    format!("sch_live_{}_{}", prefix, generate_random_hex(12))
}

pub fn generate_supervisor_token() -> String {
    let hex_s = generate_random_hex(4).to_ascii_uppercase();
    format!("PROCTOR-{}-{}", &hex_s[..4], &hex_s[4..])
}

pub fn generate_teacher_api_key(name: &str) -> String {
    let slug: String = name
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .take(6)
        .collect::<String>()
        .to_ascii_lowercase();
    let prefix = if slug.is_empty() { "guru" } else { &slug };
    format!("guru_live_{}_{}", prefix, generate_random_hex(10))
}

pub fn generate_lms_schedule_key(name: &str) -> String {
    let slug: String = name
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .take(6)
        .collect::<String>()
        .to_ascii_lowercase();
    let prefix = if slug.is_empty() { "sch" } else { &slug };
    format!("lms_sched_{}_{}", prefix, generate_random_hex(10))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aes_256_gcm_roundtrip_matches_apk_spec() {
        let api_key = "sch_live_sman1_demo_2026";
        let salt = "salt-2026-01";
        let json = r#"{"exam_id":"EX-1","title":"Test","duration_minutes":60,"questions":[]}"#;
        let (ct, nonce) = encrypt_exam_package(json, api_key, salt).unwrap();
        let plain = decrypt_exam_package(&ct, &nonce, api_key, salt).unwrap();
        assert_eq!(plain, json);
        assert!(decrypt_exam_package(&ct, &nonce, "wrong_key", salt).is_err());
    }

    #[test]
    fn sha256_hex_is_64_lowercase_chars() {
        let h = sha256_hex("PROCTOR-2026-99");
        assert_eq!(h.len(), 64);
        assert_eq!(h, h.to_ascii_lowercase());
    }

    #[test]
    fn dek_wrap_unwrap_and_hkdf_session_isolation() {
        let kek = load_kek("CHUNK_KEK");
        let exam_dek = generate_dek();
        let wrapped = wrap_dek(&kek, &exam_dek).unwrap();
        assert_ne!(wrapped.as_slice(), exam_dek.as_slice());
        assert_eq!(unwrap_dek(&kek, &wrapped).unwrap(), exam_dek);

        let s1 = derive_session_dek(&exam_dek, "11111111-1111-4111-8111-111111111111");
        let s2 = derive_session_dek(&exam_dek, "22222222-2222-4222-8222-222222222222");
        assert_ne!(s1, s2);
    }

    #[test]
    fn sec08_sec09_chunk_v2_tamper_and_aad_mismatch() {
        let exam_dek = generate_dek();
        let sid = "11111111-1111-4111-8111-111111111111";
        let sdek = derive_session_dek(&exam_dek, sid);
        let aad_a = format!("EX-A:0:{sid}");
        let aad_b = format!("EX-B:0:{sid}");
        let json = r#"{"questions":["q1"]}"#;

        let (ct_b64, nonce_b64) = encrypt_chunk_v2(&sdek, json, aad_a.as_bytes()).unwrap();
        assert_eq!(
            decrypt_chunk_v2(&sdek, &ct_b64, &nonce_b64, aad_a.as_bytes()).unwrap(),
            json
        );

        // SEC-09: AAD mismatch (exam A -> exam B) must fail
        assert!(decrypt_chunk_v2(&sdek, &ct_b64, &nonce_b64, aad_b.as_bytes()).is_err());

        // SEC-08: Tampered ciphertext must fail
        let mut raw = BASE64.decode(&ct_b64).unwrap();
        raw[0] ^= 0xFF;
        let tampered = BASE64.encode(raw);
        assert!(decrypt_chunk_v2(&sdek, &tampered, &nonce_b64, aad_a.as_bytes()).is_err());
    }
}
