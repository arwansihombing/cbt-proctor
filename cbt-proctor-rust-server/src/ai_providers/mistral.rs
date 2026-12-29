use super::{http_models_probe, openai_compat_complete, AiProvider, ProviderError};
use async_trait::async_trait;

pub struct MistralProvider;

#[async_trait]
impl AiProvider for MistralProvider {
    fn name(&self) -> &'static str {
        "mistral"
    }
    fn default_model(&self) -> &'static str {
        "mistral-small-latest"
    }
    async fn complete(&self, api_key: &str, prompt: &str) -> Result<String, ProviderError> {
        openai_compat_complete(
            "https://api.mistral.ai/v1/chat/completions",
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
        http_models_probe("https://api.mistral.ai/v1/models", api_key, true).await
    }
}
