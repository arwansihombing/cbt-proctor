use super::{http_models_probe, AiProvider, ProviderError};
use async_trait::async_trait;
use serde_json::json;
use std::time::Duration;

pub struct AnthropicProvider;

#[async_trait]
impl AiProvider for AnthropicProvider {
    fn name(&self) -> &'static str {
        "anthropic"
    }
    fn default_model(&self) -> &'static str {
        "claude-3-5-haiku-latest"
    }
    async fn complete(&self, api_key: &str, prompt: &str) -> Result<String, ProviderError> {
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(12))
            .build()
            .map_err(|e| ProviderError {
                status: 500,
                retryable: false,
                message: e.to_string(),
            })?;
        let resp = client
            .post("https://api.anthropic.com/v1/messages")
            .header("x-api-key", api_key.trim())
            .header("anthropic-version", "2023-06-01")
            .json(&json!({
                "model": self.default_model(),
                "max_tokens": 512,
                "messages": [{ "role": "user", "content": prompt }]
            }))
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
                message: format!("anthropic HTTP {status}"),
            });
        }
        let val: serde_json::Value = resp.json().await.map_err(|e| ProviderError {
            status: 502,
            retryable: false,
            message: e.to_string(),
        })?;
        val.pointer("/content/0/text")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
            .ok_or(ProviderError {
                status: 502,
                retryable: false,
                message: "empty anthropic content".into(),
            })
    }
    async fn vision(
        &self,
        api_key: &str,
        prompt: &str,
        _: &str,
        _: &str,
    ) -> Result<String, ProviderError> {
        self.complete(api_key, prompt).await
    }
    async fn test_connection(&self, api_key: &str) -> Result<bool, ProviderError> {
        http_models_probe("https://api.anthropic.com/v1/models", api_key, false).await
    }
}
