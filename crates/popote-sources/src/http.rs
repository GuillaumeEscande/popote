//! Polite HTTP: identifiable User-Agent, per-host rate limiting, retries with
//! backoff on 429/5xx (honouring `Retry-After`).

use std::collections::HashMap;
use std::io::Read;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use tokio::sync::Mutex;

#[derive(Debug, Clone)]
pub struct HttpConfig {
    pub user_agent: String,
    /// Minimum delay between two requests to the same host.
    pub min_interval: Duration,
    pub timeout: Duration,
    pub max_retries: u32,
}

pub struct HttpCtx {
    client: reqwest::Client,
    config: HttpConfig,
    next_slot: Mutex<HashMap<String, Instant>>,
}

impl HttpCtx {
    pub fn new(config: HttpConfig) -> Result<Self> {
        let client = reqwest::Client::builder()
            .user_agent(config.user_agent.clone())
            .timeout(config.timeout)
            .gzip(true)
            .build()?;
        Ok(Self {
            client,
            config,
            next_slot: Mutex::new(HashMap::new()),
        })
    }

    /// Wait until this host may be called again, then reserve the next slot.
    async fn throttle(&self, url: &str) {
        let host = url::Url::parse(url)
            .ok()
            .and_then(|u| u.host_str().map(str::to_string))
            .unwrap_or_default();
        let wait = {
            let mut slots = self.next_slot.lock().await;
            let now = Instant::now();
            let slot = slots.get(&host).copied().unwrap_or(now).max(now);
            slots.insert(host, slot + self.config.min_interval);
            slot - now
        };
        if !wait.is_zero() {
            tokio::time::sleep(wait).await;
        }
    }

    pub async fn get_text(&self, url: &str) -> Result<String> {
        let bytes = self.get_bytes(url).await?;
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }

    pub async fn get_json(&self, url: &str) -> Result<serde_json::Value> {
        let text = self.get_text(url).await?;
        serde_json::from_str(&text).with_context(|| format!("invalid JSON from {url}"))
    }

    pub async fn get_bytes(&self, url: &str) -> Result<Vec<u8>> {
        let mut attempt = 0;
        loop {
            self.throttle(url).await;
            let result = self.client.get(url).send().await;
            let (retryable, err, retry_after) = match result {
                Ok(resp) if resp.status().is_success() => {
                    let bytes = resp.bytes().await?.to_vec();
                    return Ok(gunzip_if_needed(bytes));
                }
                Ok(resp) => {
                    let status = resp.status();
                    let retry_after = resp
                        .headers()
                        .get("retry-after")
                        .and_then(|v| v.to_str().ok())
                        .and_then(|v| v.parse::<u64>().ok());
                    let retryable = status.as_u16() == 429 || status.is_server_error();
                    (retryable, format!("HTTP {status} for {url}"), retry_after)
                }
                Err(e) => (
                    e.is_timeout() || e.is_connect(),
                    format!("{e} ({url})"),
                    None,
                ),
            };
            if !retryable || attempt >= self.config.max_retries {
                bail!(err);
            }
            attempt += 1;
            let backoff = retry_after.unwrap_or(2u64.pow(attempt + 1)).min(120);
            tracing::warn!(%url, attempt, backoff, "{err}, retrying");
            tokio::time::sleep(Duration::from_secs(backoff)).await;
        }
    }
}

/// Some archives serve gzip bodies without `Content-Encoding`.
fn gunzip_if_needed(bytes: Vec<u8>) -> Vec<u8> {
    if bytes.len() > 2 && bytes[0] == 0x1f && bytes[1] == 0x8b {
        let mut out = Vec::new();
        if flate2::read::GzDecoder::new(&bytes[..])
            .read_to_end(&mut out)
            .is_ok()
        {
            return out;
        }
    }
    bytes
}
