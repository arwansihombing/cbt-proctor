pub mod anthropic;
pub mod deepseek;
pub mod gemini;
pub mod groq;
pub mod mistral;
pub mod openai;
pub mod openrouter;
pub mod xai;

use crate::auth::{authenticate_key, key_prefix};
use crate::crypto::{decrypt_with_kek, encrypt_with_kek, load_kek};
use crate::routes::AppState;
use async_trait::async_trait;
use axum::{
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use serde::Deserialize;
use serde_json::json;
use sqlx::Row;
use std::sync::Arc;
use std::time::Duration;
use uuid::Uuid;

pub const SUPPORTED_PROVIDERS: [&str; 8] = [
    "gemini",
    "groq",
    "openai",
    "anthropic",
    "deepseek",
    "mistral",
    "openrouter",
    "xai",
];

#[derive(Debug)]
#[allow(dead_code)]
pub struct ProviderError {
    pub status: u16,
    pub retryable: bool,
    pub message: String,
}

#[async_trait]
pub trait AiProvider: Send + Sync {
    #[allow(dead_code)]
    fn name(&self) -> &'static str;
    #[allow(dead_code)]
    fn default_model(&self) -> &'static str;
    async fn complete(&self, api_key: &str, prompt: &str) -> Result<String, ProviderError>;
    #[allow(dead_code)]
    async fn vision(
        &self,
        api_key: &str,
        prompt: &str,
        image_b64: &str,
        mime: &str,
    ) -> Result<String, ProviderError>;
    async fn test_connection(&self, api_key: &str) -> Result<bool, ProviderError>;
}

pub fn provider_for(name: &str) -> Option<Box<dyn AiProvider>> {
    match name.trim().to_ascii_lowercase().as_str() {
        "gemini" => Some(Box::new(gemini::GeminiProvider)),
        "groq" => Some(Box::new(groq::GroqProvider)),
        "openai" => Some(Box::new(openai::OpenAiProvider)),
        "anthropic" => Some(Box::new(anthropic::AnthropicProvider)),
        "deepseek" => Some(Box::new(deepseek::DeepSeekProvider)),
        "mistral" => Some(Box::new(mistral::MistralProvider)),
        "openrouter" => Some(Box::new(openrouter::OpenRouterProvider)),
        "xai" => Some(Box::new(xai::XaiProvider)),
        _ => None,
    }
}

pub async fn openai_compat_complete(
    endpoint: &str,
    api_key: &str,
    model: &str,
    prompt: &str,
) -> Result<String, ProviderError> {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(12))
        .build()
        .map_err(|e| ProviderError {
            status: 500,
            retryable: false,
            message: e.to_string(),
        })?;
    let resp = client
        .post(endpoint)
        .bearer_auth(api_key.trim())
        .json(&json!({
            "model": model,
            "messages": [{ "role": "user", "content": prompt }],
            "temperature": 0.1
        }))
        .send()
        .await
        .map_err(|e| ProviderError {
            status: 503,
            retryable: true,
            message: format!("network error: {e}"),
        })?;
    let status = resp.status().as_u16();
    if status == 429 || status == 503 {
        return Err(ProviderError {
            status,
            retryable: true,
            message: format!("provider returned HTTP {status}"),
        });
    }
    if !(200..300).contains(&status) {
        return Err(ProviderError {
            status,
            retryable: false,
            message: format!("provider returned HTTP {status}"),
        });
    }
    let val: serde_json::Value = resp.json().await.map_err(|e| ProviderError {
        status: 502,
        retryable: false,
        message: e.to_string(),
    })?;
    val.pointer("/choices/0/message/content")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .ok_or(ProviderError {
            status: 502,
            retryable: false,
            message: "empty provider content".to_string(),
        })
}

pub async fn http_models_probe(
    url: &str,
    api_key: &str,
    use_bearer: bool,
) -> Result<bool, ProviderError> {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(8))
        .build()
        .map_err(|e| ProviderError {
            status: 500,
            retryable: false,
            message: e.to_string(),
        })?;
    let req = if use_bearer {
        client.get(url).bearer_auth(api_key.trim())
    } else {
        client.get(url).header("x-api-key", api_key.trim())
    };
    let resp = req.send().await.map_err(|e| ProviderError {
        status: 503,
        retryable: true,
        message: format!("probe failed: {e}"),
    })?;
    let status = resp.status().as_u16();
    Ok((200..300).contains(&status))
}

/// Priority router: lowest `priority` first; retries 429/503 with fallback to next key, then None -> `local_fallback` (SEC-62..64).
#[allow(dead_code)]
pub async fn route_with_fallback<F, Fut>(
    keys: &[(String, String)], // (provider, plaintext_key)
    mut call: F,
) -> Option<(String, String)>
where
    F: FnMut(&str, &str) -> Fut,
    Fut: std::future::Future<Output = Result<String, ProviderError>>,
{
    for (provider, key) in keys {
        if let Ok(text) = call(provider, key).await {
            return Some((provider.clone(), text));
        }
    }
    None
}

#[derive(Debug, Deserialize)]
pub struct AddAiKeyRequest {
    pub provider: String,
    pub api_key: String,
    #[serde(default = "default_priority")]
    pub priority: i32,
}

fn default_priority() -> i32 {
    10
}

fn err_resp(err: (StatusCode, &'static str, &'static str)) -> Response {
    (
        err.0,
        Json(json!({ "status": "ERROR", "code": err.1, "message": err.2 })),
    )
        .into_response()
}

/// POST /api/v1/teacher/ai-keys — encrypts with AI_KEY_KEK, never returns plaintext (SEC-61, SEC-65).
pub async fn add_teacher_ai_key(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(req): Json<AddAiKeyRequest>,
) -> Response {
    let auth = match authenticate_key(
        state.db.pool(),
        &headers,
        "/api/v1/teacher/ai-keys",
        "teacher:ai_keys:*",
    )
    .await
    {
        Ok(a) => a,
        Err(e) => return err_resp(e),
    };
    let prov = req.provider.trim().to_ascii_lowercase();
    if !SUPPORTED_PROVIDERS.contains(&prov.as_str()) {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "status": "ERROR", "message": "Provider AI tidak didukung." })),
        )
            .into_response();
    }
    if req.api_key.trim().is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "status": "ERROR", "message": "API key wajib diisi." })),
        )
            .into_response();
    }
    let kek = load_kek("AI_KEY_KEK");
    let encrypted = match encrypt_with_kek(&kek, req.api_key.trim().as_bytes()) {
        Ok(b) => b,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "status": "ERROR", "message": e })),
            )
                .into_response()
        }
    };
    let prefix = key_prefix(&req.api_key);
    let id = Uuid::new_v4();
    let res = sqlx::query(
        "INSERT INTO teacher_ai_keys (id, teacher_id, tenant_id, provider, key_encrypted, prefix, priority)
         VALUES ($1,$2,$3,$4,$5,$6,$7)",
    )
    .bind(id)
    .bind(&auth.owner_id)
    .bind(auth.tenant_id)
    .bind(&prov)
    .bind(encrypted)
    .bind(&prefix)
    .bind(req.priority)
    .execute(state.db.pool())
    .await;

    match res {
        Ok(_) => (
            StatusCode::OK,
            Json(json!({ "id": id, "provider": prov, "prefix": prefix, "priority": req.priority })),
        )
            .into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "status": "ERROR", "message": e.to_string() })),
        )
            .into_response(),
    }
}

/// GET /api/v1/teacher/ai-keys — returns ONLY prefix, provider, priority, last_used_at, error_count.
pub async fn list_teacher_ai_keys(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Response {
    let auth = match authenticate_key(
        state.db.pool(),
        &headers,
        "/api/v1/teacher/ai-keys",
        "teacher:ai_keys:*",
    )
    .await
    {
        Ok(a) => a,
        Err(e) => return err_resp(e),
    };
    let rows = sqlx::query(
        "SELECT id, provider, prefix, priority, last_used_at, error_count, created_at
         FROM teacher_ai_keys
         WHERE tenant_id = $1 AND teacher_id = $2
         ORDER BY priority ASC, created_at ASC",
    )
    .bind(auth.tenant_id)
    .bind(&auth.owner_id)
    .fetch_all(state.db.pool())
    .await
    .unwrap_or_default();

    let keys: Vec<_> = rows
        .into_iter()
        .map(|r| {
            json!({
                "id": r.get::<Uuid, _>(0),
                "provider": r.get::<String, _>(1),
                "prefix": r.get::<String, _>(2),
                "priority": r.get::<i32, _>(3),
                "last_used_at": r.get::<Option<chrono::DateTime<chrono::Utc>>, _>(4),
                "error_count": r.get::<i32, _>(5),
                "created_at": r.get::<chrono::DateTime<chrono::Utc>, _>(6),
            })
        })
        .collect();
    (StatusCode::OK, Json(json!({ "keys": keys }))).into_response()
}

/// DELETE /api/v1/teacher/ai-keys/:id
pub async fn delete_teacher_ai_key(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
) -> Response {
    let auth = match authenticate_key(
        state.db.pool(),
        &headers,
        "/api/v1/teacher/ai-keys",
        "teacher:ai_keys:*",
    )
    .await
    {
        Ok(a) => a,
        Err(e) => return err_resp(e),
    };
    let res = sqlx::query(
        "DELETE FROM teacher_ai_keys WHERE id = $1 AND tenant_id = $2 AND teacher_id = $3",
    )
    .bind(id)
    .bind(auth.tenant_id)
    .bind(&auth.owner_id)
    .execute(state.db.pool())
    .await;
    match res {
        Ok(r) if r.rows_affected() > 0 => {
            (StatusCode::OK, Json(json!({ "status": "DELETED" }))).into_response()
        }
        Ok(_) => (
            StatusCode::NOT_FOUND,
            Json(json!({ "status": "ERROR", "message": "AI key tidak ditemukan." })),
        )
            .into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "status": "ERROR", "message": e.to_string() })),
        )
            .into_response(),
    }
}

/// POST /api/v1/teacher/ai-keys/:id/test
pub async fn test_teacher_ai_key(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
) -> Response {
    let auth = match authenticate_key(
        state.db.pool(),
        &headers,
        "/api/v1/teacher/ai-keys/test",
        "teacher:ai_keys:*",
    )
    .await
    {
        Ok(a) => a,
        Err(e) => return err_resp(e),
    };
    let row = sqlx::query(
        "SELECT provider, key_encrypted FROM teacher_ai_keys WHERE id = $1 AND tenant_id = $2 AND teacher_id = $3",
    )
    .bind(id)
    .bind(auth.tenant_id)
    .bind(&auth.owner_id)
    .fetch_optional(state.db.pool())
    .await;
    let Some(r) = row.ok().flatten() else {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({ "status": "ERROR", "message": "AI key tidak ditemukan." })),
        )
            .into_response();
    };
    let provider_name: String = r.get(0);
    let enc: Vec<u8> = r.get(1);
    let kek = load_kek("AI_KEY_KEK");
    let Ok(plain_bytes) = decrypt_with_kek(&kek, &enc) else {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "status": "ERROR", "message": "Gagal mendekripsi key." })),
        )
            .into_response();
    };
    let plain_key = String::from_utf8_lossy(&plain_bytes).to_string();
    let Some(provider) = provider_for(&provider_name) else {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "status": "ERROR", "message": "Provider tidak dikenal." })),
        )
            .into_response();
    };
    match provider.test_connection(&plain_key).await {
        Ok(ok) => (
            StatusCode::OK,
            Json(json!({ "provider": provider_name, "ok": ok })),
        )
            .into_response(),
        Err(e) => (
            StatusCode::BAD_GATEWAY,
            Json(json!({ "provider": provider_name, "ok": false, "message": e.message })),
        )
            .into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_eight_providers_registered() {
        for p in SUPPORTED_PROVIDERS {
            assert!(provider_for(p).is_some(), "missing provider {p}");
        }
    }

    #[tokio::test]
    async fn sec63_sec64_fallback_on_429_and_all_fail() {
        let keys = vec![
            ("gemini".to_string(), "k1".to_string()),
            ("groq".to_string(), "k2".to_string()),
        ];
        // First fails 429, second succeeds
        let res = route_with_fallback(&keys, |prov, _| {
            let p = prov.to_string();
            async move {
                if p == "gemini" {
                    Err(ProviderError {
                        status: 429,
                        retryable: true,
                        message: "rate limit".into(),
                    })
                } else {
                    Ok("ok-from-groq".into())
                }
            }
        })
        .await;
        assert_eq!(res.unwrap().0, "groq");

        // All fail -> None (caller uses local_fallback)
        let all_fail = route_with_fallback(&keys, |_, _| async {
            Err(ProviderError {
                status: 503,
                retryable: true,
                message: "down".into(),
            })
        })
        .await;
        assert!(all_fail.is_none());
    }
}
