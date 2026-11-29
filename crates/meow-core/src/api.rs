//! Thin, synchronous client for the meow-headless (Clash-compatible) API.
//!
//! The client is deliberately synchronous: the UI calls it from a GPUI
//! background task, which keeps the UI thread free while avoiding a second
//! async runtime. All endpoints are localhost and serialized requests are
//! small, so this is both simpler and easier to test.

use std::collections::BTreeMap;
use std::time::{Duration, SystemTime};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
use serde::{Deserialize, Serialize, de::DeserializeOwned};

use crate::error::ApiError;
use crate::model::{ConfigResponse, ProxiesResponse, Snapshot, VersionInfo};

const USER_AGENT: &str = concat!("meow-desktop/", env!("CARGO_PKG_VERSION"));
/// RFC 3986 unreserved characters stay literal; everything else (including
/// `/`, spaces and emoji) is encoded.
const URL_COMPONENT: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'.')
    .remove(b'_')
    .remove(b'~');
const DELAY_TEST_URL: &str = "https://www.gstatic.com/generate_204";

#[derive(Debug, Clone, Deserialize, Default)]
struct ConnectionsResponse {
    #[serde(rename = "downloadTotal", default)]
    download_total: u64,
    #[serde(rename = "uploadTotal", default)]
    upload_total: u64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TrafficTotals {
    pub download: u64,
    pub upload: u64,
}

#[derive(Clone)]
pub struct MeowClient {
    base_url: String,
    secret: Option<String>,
    api_agent: ureq::Agent,
    delay_agent: ureq::Agent,
}

impl std::fmt::Debug for MeowClient {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("MeowClient")
            .field("base_url", &self.base_url)
            .field("secret", &self.secret.as_ref().map(|_| "<redacted>"))
            .finish_non_exhaustive()
    }
}

impl MeowClient {
    pub fn new(base_url: impl Into<String>) -> Result<Self, ApiError> {
        let base_url = base_url.into().trim().trim_end_matches('/').to_string();
        if !base_url.starts_with("http://") && !base_url.starts_with("https://") {
            return Err(ApiError::InvalidBaseUrl(base_url));
        }

        let api_agent = ureq::AgentBuilder::new()
            .timeout(Duration::from_secs(15))
            .timeout_connect(Duration::from_secs(2))
            .timeout_read(Duration::from_secs(5))
            .timeout_write(Duration::from_secs(4))
            .redirects(0)
            .build();
        // A group delay test waits for the core's own 5s timeout, plus the
        // upstream response, so the HTTP read timeout has to be longer.
        let delay_agent = ureq::AgentBuilder::new()
            .timeout(Duration::from_secs(35))
            .timeout_connect(Duration::from_secs(2))
            .timeout_read(Duration::from_secs(30))
            .timeout_write(Duration::from_secs(4))
            .redirects(0)
            .build();

        Ok(Self {
            base_url,
            secret: None,
            api_agent,
            delay_agent,
        })
    }

    pub fn with_secret(mut self, secret: Option<String>) -> Self {
        self.secret = secret.filter(|secret| !secret.is_empty());
        self
    }

    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    /// Fetch the whole read model. `/proxies` is required; version and config
    /// are best-effort so a slightly different meow build still works.
    pub fn fetch_snapshot(&self) -> Result<Snapshot, ApiError> {
        let proxies: ProxiesResponse = self.get_json(&self.api_agent, "/proxies")?;
        if proxies.proxies.is_empty() {
            return Err(ApiError::Decode(
                "proxies 响应为空，可能不是 meow API".to_string(),
            ));
        }

        let version = self
            .get_json::<VersionInfo>(&self.api_agent, "/version")
            .ok()
            .map(|info| info.version)
            .filter(|version| !version.is_empty());
        let mode = self
            .get_json::<ConfigResponse>(&self.api_agent, "/configs")
            .ok()
            .map(|config| config.mode)
            .filter(|mode| !mode.is_empty());

        Ok(Snapshot::from_api(
            proxies,
            version,
            mode,
            SystemTime::now(),
        ))
    }

    pub fn switch_proxy(&self, group: &str, node: &str) -> Result<(), ApiError> {
        let url = self.url(&format!(
            "/proxies/{}",
            utf8_percent_encode(group, URL_COMPONENT)
        ));
        let response = self
            .api_agent
            .put(&url)
            .set("Accept", "application/json")
            .set("Content-Type", "application/json")
            .set("User-Agent", USER_AGENT)
            .set_optional_authorization(self.secret.as_deref())
            .send_json(SwitchBody { name: node })
            .map_err(|error| self.map_error(&url, error))?;

        let status = response.status();
        if !(200..300).contains(&status) {
            return Err(ApiError::Status {
                url,
                status,
                body: response.into_string().unwrap_or_default(),
            });
        }
        Ok(())
    }

    /// Ask the core to measure every member of a group.
    pub fn group_delay(&self, group: &str) -> Result<BTreeMap<String, u32>, ApiError> {
        self.group_delay_with_timeout(group, 5000)
    }

    pub fn group_delay_with_timeout(
        &self,
        group: &str,
        timeout_ms: u32,
    ) -> Result<BTreeMap<String, u32>, ApiError> {
        let group = utf8_percent_encode(group, URL_COMPONENT);
        let test_url = utf8_percent_encode(DELAY_TEST_URL, URL_COMPONENT);
        self.get_json(
            &self.delay_agent,
            &format!("/group/{group}/delay?url={test_url}&timeout={timeout_ms}"),
        )
    }

    pub fn connections_totals(&self) -> Result<TrafficTotals, ApiError> {
        let response: ConnectionsResponse = self.get_json(&self.api_agent, "/connections")?;
        Ok(TrafficTotals {
            download: response.download_total,
            upload: response.upload_total,
        })
    }

    /// Fetch only `/version`; useful for service readiness probes.
    pub fn probe_version(&self) -> Result<VersionInfo, ApiError> {
        self.get_json(&self.api_agent, "/version")
    }

    /// Hot-reload a complete config through the external controller.
    pub fn reload_config(&self, config: &[u8]) -> Result<(), ApiError> {
        let url = self.url("/configs?force=true");
        let payload = serde_json::json!({ "payload": BASE64.encode(config) });
        let response = self
            .api_agent
            .put(&url)
            .set("Accept", "application/json")
            .set("Content-Type", "application/json")
            .set("User-Agent", USER_AGENT)
            .set_optional_authorization(self.secret.as_deref())
            .send_json(payload)
            .map_err(|error| self.map_error(&url, error))?;

        let status = response.status();
        if !(200..300).contains(&status) {
            return Err(ApiError::Status {
                url,
                status,
                body: response.into_string().unwrap_or_default(),
            });
        }
        Ok(())
    }

    fn get_json<T: DeserializeOwned>(
        &self,
        agent: &ureq::Agent,
        path: &str,
    ) -> Result<T, ApiError> {
        let url = self.url(path);
        let response = agent
            .get(&url)
            .set("Accept", "application/json")
            .set("User-Agent", USER_AGENT)
            .set_optional_authorization(self.secret.as_deref())
            .call()
            .map_err(|error| self.map_error(&url, error))?;

        let body = response
            .into_string()
            .map_err(|error| ApiError::Decode(format!("{url}: {error}")))?;
        serde_json::from_str(&body).map_err(|error| {
            ApiError::Decode(format!("{url}: {error}; body: {}", truncate(&body, 300)))
        })
    }

    fn url(&self, path: &str) -> String {
        if path.starts_with('/') {
            format!("{}{}", self.base_url, path)
        } else {
            format!("{}/{}", self.base_url, path)
        }
    }

    fn map_error(&self, url: &str, error: ureq::Error) -> ApiError {
        match error {
            ureq::Error::Status(status, response) => ApiError::Status {
                url: url.to_string(),
                status,
                body: truncate(&response.into_string().unwrap_or_default(), 500),
            },
            ureq::Error::Transport(error) => ApiError::Transport {
                url: url.to_string(),
                message: error
                    .message()
                    .map(str::to_string)
                    .unwrap_or_else(|| error.to_string()),
            },
        }
    }
}

#[derive(Serialize)]
struct SwitchBody<'a> {
    name: &'a str,
}

trait RequestAuthExt {
    fn set_optional_authorization(self, secret: Option<&str>) -> Self;
}

impl RequestAuthExt for ureq::Request {
    fn set_optional_authorization(self, secret: Option<&str>) -> Self {
        match secret {
            Some(secret) if !secret.is_empty() => {
                self.set("Authorization", &format!("Bearer {secret}"))
            }
            _ => self,
        }
    }
}

fn truncate(value: &str, max_chars: usize) -> String {
    let mut chars = value.chars();
    let truncated: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{truncated}…")
    } else {
        truncated
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_non_http_base_urls() {
        assert!(matches!(
            MeowClient::new("127.0.0.1:9090"),
            Err(ApiError::InvalidBaseUrl(_))
        ));
    }

    #[test]
    fn trims_trailing_slash() {
        let client = MeowClient::new("http://127.0.0.1:9090/").unwrap();
        assert_eq!(client.base_url(), "http://127.0.0.1:9090");
    }

    #[test]
    fn encodes_group_names_as_path_segments() {
        assert_eq!(
            utf8_percent_encode("节点选择", URL_COMPONENT).to_string(),
            "%E8%8A%82%E7%82%B9%E9%80%89%E6%8B%A9"
        );
        assert_eq!(
            utf8_percent_encode("台湾-自动", URL_COMPONENT).to_string(),
            "%E5%8F%B0%E6%B9%BE-%E8%87%AA%E5%8A%A8"
        );
    }
}
