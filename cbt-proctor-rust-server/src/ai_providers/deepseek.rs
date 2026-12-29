use super::{http_models_probe, openai_compat_complete, AiProvider, ProviderError};
use async_trait::async_trait;

pub struct DeepSeekProvider;

#[async_trait]
impl AiProvider for DeepSeekProvider {
    fn name(&self) -> &'static str {
        "deepseek"
    }
    fn default_model(&self) -> &'static str {
        "deepseek-chat"
    }
    async fn complete(&self, api_key: &str, prompt: &str) -> Result<String, ProviderError> {
        openai_compat_complete(
            "https://api.deepseek.com/chat/completions",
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
        http_models_probe("https://api.deepseek.com/models", api_key, true).await
    }
}
