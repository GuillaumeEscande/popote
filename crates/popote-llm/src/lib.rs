//! Minimal LLM client returning JSON objects.
//!
//! Two dialects are supported behind the [`LlmClient`] trait:
//! * `ollama`: native `/api/chat`, lets us disable "thinking" (`think:false`),
//!   which is 5–10× faster for reasoning models.
//! * `openai`: any OpenAI-compatible server (`/v1/chat/completions`): LM
//!   Studio, vLLM, llama.cpp server…
//!
//! Constrained decoding (`format` / `response_format`) is optional because some
//! runners (Ollama MLX) do not support it: in that case the schema is given in
//! the prompt and the caller validates the result and retries.

use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail};
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Dialect {
    Ollama,
    Openai,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LlmConfig {
    pub dialect: Dialect,
    /// `http://localhost:11434` for Ollama, `http://localhost:1234/v1` for an
    /// OpenAI-compatible server.
    pub base_url: String,
    pub model: String,
    #[serde(default = "default_temperature")]
    pub temperature: f32,
    /// Send the JSON schema for constrained decoding.
    #[serde(default)]
    pub constrained: bool,
    #[serde(default = "default_timeout")]
    pub timeout_secs: u64,
    #[serde(default)]
    pub api_key: Option<String>,
    /// Context window requested from Ollama.
    #[serde(default = "default_num_ctx")]
    pub num_ctx: u32,
}

fn default_temperature() -> f32 {
    0.2
}
fn default_timeout() -> u64 {
    300
}
fn default_num_ctx() -> u32 {
    16384
}

#[derive(Debug, Clone)]
pub struct Message {
    pub role: &'static str,
    pub content: String,
}

impl Message {
    pub fn system(c: impl Into<String>) -> Self {
        Self {
            role: "system",
            content: c.into(),
        }
    }
    pub fn user(c: impl Into<String>) -> Self {
        Self {
            role: "user",
            content: c.into(),
        }
    }
    pub fn assistant(c: impl Into<String>) -> Self {
        Self {
            role: "assistant",
            content: c.into(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct JsonResponse {
    pub value: Value,
    pub raw: String,
    pub prompt_tokens: u64,
    pub completion_tokens: u64,
    pub duration: Duration,
}

#[async_trait]
pub trait LlmClient: Send + Sync {
    fn model(&self) -> &str;
    /// Ask for a JSON object. `schema` is used for constrained decoding when
    /// enabled; callers must still validate the result.
    async fn complete_json(&self, messages: &[Message], schema: &Value) -> Result<JsonResponse>;
}

pub fn client(config: LlmConfig) -> Result<Box<dyn LlmClient>> {
    let http = reqwest::Client::builder()
        .timeout(Duration::from_secs(config.timeout_secs))
        .build()?;
    Ok(Box::new(HttpLlm { config, http }))
}

struct HttpLlm {
    config: LlmConfig,
    http: reqwest::Client,
}

#[async_trait]
impl LlmClient for HttpLlm {
    fn model(&self) -> &str {
        &self.config.model
    }

    async fn complete_json(&self, messages: &[Message], schema: &Value) -> Result<JsonResponse> {
        let msgs: Vec<Value> = messages
            .iter()
            .map(|m| json!({"role": m.role, "content": m.content}))
            .collect();
        let started = Instant::now();
        let (raw, prompt_tokens, completion_tokens) = match self.config.dialect {
            Dialect::Ollama => {
                let mut body = json!({
                    "model": self.config.model,
                    "messages": msgs,
                    "stream": false,
                    "think": false,
                    "options": {"temperature": self.config.temperature, "num_ctx": self.config.num_ctx},
                });
                if self.config.constrained {
                    body["format"] = schema.clone();
                }
                let url = format!("{}/api/chat", self.config.base_url.trim_end_matches('/'));
                let resp: Value = self.post(&url, &body).await?;
                (
                    resp["message"]["content"]
                        .as_str()
                        .unwrap_or_default()
                        .to_string(),
                    resp["prompt_eval_count"].as_u64().unwrap_or(0),
                    resp["eval_count"].as_u64().unwrap_or(0),
                )
            }
            Dialect::Openai => {
                let mut body = json!({
                    "model": self.config.model,
                    "messages": msgs,
                    "temperature": self.config.temperature,
                });
                if self.config.constrained {
                    body["response_format"] = json!({
                        "type": "json_schema",
                        "json_schema": {"name": "recipe", "schema": schema, "strict": true}
                    });
                }
                let url = format!(
                    "{}/chat/completions",
                    self.config.base_url.trim_end_matches('/')
                );
                let resp: Value = self.post(&url, &body).await?;
                (
                    resp["choices"][0]["message"]["content"]
                        .as_str()
                        .unwrap_or_default()
                        .to_string(),
                    resp["usage"]["prompt_tokens"].as_u64().unwrap_or(0),
                    resp["usage"]["completion_tokens"].as_u64().unwrap_or(0),
                )
            }
        };
        let value = extract_json(&raw)
            .with_context(|| format!("LLM did not return JSON: {}", truncate(&raw, 300)))?;
        Ok(JsonResponse {
            value,
            raw,
            prompt_tokens,
            completion_tokens,
            duration: started.elapsed(),
        })
    }
}

impl HttpLlm {
    async fn post(&self, url: &str, body: &Value) -> Result<Value> {
        let mut req = self.http.post(url).json(body);
        if let Some(key) = &self.config.api_key {
            req = req.bearer_auth(key);
        }
        let resp = req
            .send()
            .await
            .with_context(|| format!("LLM request to {url}"))?;
        let status = resp.status();
        let text = resp.text().await?;
        if !status.is_success() {
            bail!("LLM HTTP {status}: {}", truncate(&text, 300));
        }
        let v: Value = serde_json::from_str(&text)?;
        if let Some(err) = v.get("error") {
            return Err(anyhow!("LLM error: {err}"));
        }
        Ok(v)
    }
}

/// Extract the first JSON object from a model answer (tolerates code fences
/// and leading prose).
pub fn extract_json(raw: &str) -> Result<Value> {
    let trimmed = raw.trim();
    if let Ok(v) = serde_json::from_str::<Value>(trimmed) {
        return Ok(v);
    }
    let start = trimmed
        .find('{')
        .ok_or_else(|| anyhow!("no '{{' in answer"))?;
    let end = trimmed
        .rfind('}')
        .ok_or_else(|| anyhow!("no '}}' in answer"))?;
    anyhow::ensure!(end > start, "malformed JSON object");
    Ok(serde_json::from_str(&trimmed[start..=end])?)
}

pub fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        s.chars().take(max).collect::<String>() + "…"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_json_from_fences() {
        let v = extract_json("```json\n{\"a\": 1}\n```").unwrap();
        assert_eq!(v["a"], 1);
        let v = extract_json("Voici : {\"a\": {\"b\": 2}} merci").unwrap();
        assert_eq!(v["a"]["b"], 2);
    }
}
