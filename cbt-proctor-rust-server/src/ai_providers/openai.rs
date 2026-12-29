use super::{http_models_probe, openai_compat_complete, AiProvider, ProviderError};
use async_trait::async_trait;

pub struct OpenAiProvider;

#[async_trait]
impl AiProvider for OpenAiProvider {
    fn name(&self) -> &'static str {
        "openai"
    }
    fn default_model(&self) -> &'static str {
        "gpt-4o-mini"
    }
    async fn complete(&self, api_key: &str, prompt: &str) -> Result<String, ProviderError> {
        openai_compat_complete(
            "https://api.openai.com/v1/chat/completions",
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
        http_models_probe("https://api.openai.com/v1/models", api_key, true).await
    }
}
