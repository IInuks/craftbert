//! Shared HTTP client: User-Agent, retry with backoff, rate-limit handling.

use crate::error::{Error, Result};
use reqwest::{header::HeaderMap, Method, RequestBuilder, Response, StatusCode};
use serde::de::DeserializeOwned;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Semaphore;

pub const USER_AGENT: &str = "craftbert/0.1 (github.com/IInuks/craftbert)";
const MAX_RETRIES: u32 = 4;

#[derive(Clone)]
pub struct Http {
    pub(crate) client: reqwest::Client,
    /// Limits concurrent requests (be nice to the APIs).
    permits: Arc<Semaphore>,
}

impl Http {
    pub fn new(user_agent: &str) -> Self {
        let client = reqwest::Client::builder()
            .user_agent(user_agent)
            .connect_timeout(Duration::from_secs(15))
            .timeout(Duration::from_secs(120))
            .build()
            .expect("reqwest client");
        Http {
            client,
            permits: Arc::new(Semaphore::new(8)),
        }
    }

    /// Sends a request built by `build` (called again for each retry).
    /// Retries on connection errors, 429 and 5xx with backoff; honours
    /// `Retry-After` and `X-Ratelimit-Reset`.
    pub async fn send(
        &self,
        source_name: &'static str,
        build: impl Fn(&reqwest::Client) -> RequestBuilder,
    ) -> Result<Response> {
        let mut attempt = 0;
        loop {
            let res = {
                let _permit = self.permits.acquire().await.expect("semaphore");
                build(&self.client).send().await
            };
            match res {
                Ok(resp) => {
                    let status = resp.status();
                    if status.is_success() {
                        // Slow down proactively when the bucket is nearly empty.
                        if let Some(rem) = header_u64(resp.headers(), "x-ratelimit-remaining") {
                            if rem < 5 {
                                let wait = header_u64(resp.headers(), "x-ratelimit-reset")
                                    .unwrap_or(5)
                                    .min(60);
                                tracing::debug!("{source_name}: rate limit low, waiting {wait}s");
                                tokio::time::sleep(Duration::from_secs(wait)).await;
                            }
                        }
                        return Ok(resp);
                    }
                    let retryable =
                        status == StatusCode::TOO_MANY_REQUESTS || status.is_server_error();
                    if retryable && attempt < MAX_RETRIES {
                        let wait = header_u64(resp.headers(), "retry-after")
                            .or_else(|| header_u64(resp.headers(), "x-ratelimit-reset"))
                            .map(Duration::from_secs)
                            .unwrap_or_else(|| backoff(attempt))
                            .min(Duration::from_secs(60));
                        tracing::warn!("{source_name}: {status}, retry in {wait:?}");
                        tokio::time::sleep(wait).await;
                        attempt += 1;
                        continue;
                    }
                    let url = resp.url().to_string();
                    let body = resp.text().await.unwrap_or_default();
                    return Err(Error::Api {
                        source_name,
                        status: status.as_u16(),
                        url,
                        body: body.chars().take(500).collect(),
                    });
                }
                Err(e) if attempt < MAX_RETRIES && (e.is_connect() || e.is_timeout()) => {
                    tracing::warn!("{source_name}: {e}, retrying");
                    tokio::time::sleep(backoff(attempt)).await;
                    attempt += 1;
                }
                Err(e) => return Err(e.into()),
            }
        }
    }

    pub async fn json<T: DeserializeOwned>(
        &self,
        source_name: &'static str,
        build: impl Fn(&reqwest::Client) -> RequestBuilder,
    ) -> Result<T> {
        let resp = self.send(source_name, build).await?;
        let bytes = resp.bytes().await?;
        Ok(serde_json::from_slice(&bytes)?)
    }

    pub async fn get_json<T: DeserializeOwned>(
        &self,
        source_name: &'static str,
        url: &str,
    ) -> Result<T> {
        self.json(source_name, |c| c.request(Method::GET, url))
            .await
    }
}

fn backoff(attempt: u32) -> Duration {
    Duration::from_millis(500 * 2u64.pow(attempt))
}

fn header_u64(h: &HeaderMap, name: &str) -> Option<u64> {
    h.get(name)?.to_str().ok()?.trim().parse().ok()
}
