use super::{http_models_probe, AiProvider, ProviderError};
use async_trait::async_trait;
use serde_json::json;
use std::time::Duration;

pub struct GeminiProvider;

#[async_trait]
impl AiProvider for GeminiProvider {
    fn name(&self) -> &'static str {
        "gemini"
    }
    fn default_model(&self) -> &'static str {
        "gemini-2.5-flash"
    }
    async fn complete(&self, api_key: &str, prompt: &str) -> Result<String, ProviderError> {
        let url = format!(
            "https://generativelanguage.googleapis.com/v1beta/models/{}:generateContent?key={}",
            self.default_model(),
            api_key.trim()
        );
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(12))
            .build()
            .map_err(|e| ProviderError {
                status: 500,
                retryable: false,
                message: e.to_string(),
            })?;
        let resp = client
            .post(&url)
            .json(&json!({ "contents": [{ "parts": [{ "text": prompt }] }] }))
            .send()
            .await
            .map_err(|e| ProviderError {
                status: 503,
                retryable: true,
                message: e.to_string(),
            })?;
        let status = resp.status().as_u16();
        if status == 429 || status == 503 || !(200..300).contains(&status) {
            return Err(ProviderError {
                status,
                retryable: status == 429 || status == 503,
                message: format!("gemini HTTP {status}"),
            });
        }
        let val: serde_json::Value = resp.json().await.map_err(|e| ProviderError {
            status: 502,
            retryable: false,
            message: e.to_string(),
        })?;
        val.pointer("/candidates/0/content/parts/0/text")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
            .ok_or(ProviderError {
                status: 502,
                retryable: false,
                message: "empty gemini content".into(),
            })
    }
    async fn vision(
        &self,
        api_key: &str,
        prompt: &str,
        _image_b64: &str,
        _mime: &str,
    ) -> Result<String, ProviderError> {
        self.complete(api_key, prompt).await
    }
    async fn test_connection(&self, api_key: &str) -> Result<bool, ProviderError> {
        let url = format!(
            "https://generativelanguage.googleapis.com/v1beta/models?key={}",
            api_key.trim()
        );
        http_models_probe(&url, "", false).await
    }
}
