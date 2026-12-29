use super::{http_models_probe, openai_compat_complete, AiProvider, ProviderError};
use async_trait::async_trait;

pub struct GroqProvider;

#[async_trait]
impl AiProvider for GroqProvider {
    fn name(&self) -> &'static str {
        "groq"
    }
    fn default_model(&self) -> &'static str {
        "llama-3.3-70b-versatile"
    }
    async fn complete(&self, api_key: &str, prompt: &str) -> Result<String, ProviderError> {
        openai_compat_complete(
            "https://api.groq.com/openai/v1/chat/completions",
            api_key,
            self.default_model(),
            prompt,
        )
        .await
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
        http_models_probe("https://api.groq.com/openai/v1/models", api_key, true).await
    }
}
