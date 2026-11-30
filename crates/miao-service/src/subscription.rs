//! Subscription download and the daily update pipeline.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::config::{ConfigOptions, build_config};
use crate::error::ServiceError;
use crate::paths::ServicePaths;
use crate::validate::validate_config;

const SUBSCRIPTION_UA: &str = "clash-verge/v2.5.10";
const MAX_SUBSCRIPTION_BYTES: u64 = 8 * 1024 * 1024;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SubscriptionStatus {
    pub checked_at_unix: u64,
    pub success: bool,
    pub changed: bool,
    pub error: Option<String>,
}

impl SubscriptionStatus {
    pub fn read(path: &Path) -> Option<Self> {
        serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()
    }

    pub fn write(&self, path: &Path) -> Result<(), ServiceError> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(self)?)?;
        set_mode(&tmp, 0o644)?;
        std::fs::rename(&tmp, path)?;
        Ok(())
    }
}

pub fn download_subscription(url: &str) -> Result<DownloadedSubscription, ServiceError> {
    validate_subscription_url(url)?;

    let agent = ureq::AgentBuilder::new()
        .resolver(ipv4_first_resolver)
        .timeout(Duration::from_secs(120))
        .timeout_connect(Duration::from_secs(10))
        .timeout_read(Duration::from_secs(60))
        .timeout_write(Duration::from_secs(10))
        .build();

    // Subscription endpoints reached through flaky proxy paths sometimes drop
    // the TLS handshake; a couple of immediate retries usually gets through.
    const ATTEMPTS: u32 = 4;
    let mut last_transport_error = None;
    for attempt in 0..ATTEMPTS {
        let response = match agent.get(url).set("User-Agent", SUBSCRIPTION_UA).call() {
            Ok(response) => response,
            Err(ureq::Error::Transport(error)) => {
                last_transport_error = Some(error.to_string());
                if attempt + 1 < ATTEMPTS {
                    std::thread::sleep(Duration::from_millis(300 * u64::from(attempt + 1)));
                }
                continue;
            }
            Err(error) => {
                return Err(ServiceError::Subscription(format!("下载失败：{error}")));
            }
        };

        let quota = response
            .header("subscription-userinfo")
            .and_then(parse_subscription_userinfo);
        let mut reader = response.into_reader().take(MAX_SUBSCRIPTION_BYTES + 1);
        let mut bytes = Vec::new();
        reader.read_to_end(&mut bytes)?;
        if bytes.len() as u64 > MAX_SUBSCRIPTION_BYTES {
            return Err(ServiceError::Subscription(
                "订阅文件超过 8 MiB，已拒绝".to_string(),
            ));
        }
        if bytes.is_empty() {
            return Err(ServiceError::Subscription("订阅文件为空".to_string()));
        }
        return Ok(DownloadedSubscription { bytes, quota });
    }

    Err(ServiceError::Subscription(format!(
        "下载失败：{}",
        last_transport_error.unwrap_or_else(|| "网络连接中断".to_string())
    )))
}

/// A downloaded subscription plus the usage header some providers send
/// instead of embedding quota info nodes in the configuration.
pub struct DownloadedSubscription {
    pub bytes: Vec<u8>,
    pub quota: Option<SubscriptionQuota>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubscriptionQuota {
    pub upload: u64,
    pub download: u64,
    pub total: u64,
    pub expire: Option<i64>,
    pub checked_at_unix: u64,
}

impl SubscriptionQuota {
    pub fn read(path: &Path) -> Option<Self> {
        serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()
    }

    pub fn write(&self, path: &Path) -> Result<(), ServiceError> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(self)?)?;
        set_mode(&tmp, 0o644)?;
        std::fs::rename(&tmp, path)?;
        Ok(())
    }

    pub fn to_quota(&self) -> miao_core::Quota {
        miao_core::Quota::from_subscription_usage(
            self.upload,
            self.download,
            self.total,
            self.expire,
        )
    }
}

/// Parse the `subscription-userinfo` response header, e.g.
/// `upload=1; download=2; total=100; expire=1798518391`.
pub fn parse_subscription_userinfo(value: &str) -> Option<SubscriptionQuota> {
    let mut quota = SubscriptionQuota {
        checked_at_unix: now_unix(),
        ..SubscriptionQuota::default()
    };
    let mut found = false;

    for part in value.split(';') {
        let Some((key, raw)) = part.trim().split_once('=') else {
            continue;
        };
        let raw = raw.trim();
        match key.trim().to_ascii_lowercase().as_str() {
            "upload" => {
                if let Ok(value) = raw.parse() {
                    quota.upload = value;
                    found = true;
                }
            }
            "download" => {
                if let Ok(value) = raw.parse() {
                    quota.download = value;
                    found = true;
                }
            }
            "total" => {
                if let Ok(value) = raw.parse() {
                    quota.total = value;
                    found = true;
                }
            }
            "expire" => {
                if let Ok(value) = raw.parse() {
                    quota.expire = Some(value);
                    found = true;
                }
            }
            _ => {}
        }
    }

    found.then_some(quota)
}

pub fn build_subscription_config(
    subscription: &[u8],
    options: &ConfigOptions,
) -> Result<Vec<u8>, ServiceError> {
    Ok(build_config(subscription, options)?)
}

pub fn read_subscription_url(path: &Path) -> Result<String, ServiceError> {
    let url = std::fs::read_to_string(path)?.trim().to_string();
    validate_subscription_url(&url)?;
    Ok(url)
}

pub fn write_subscription_url(path: &Path, url: &str) -> Result<(), ServiceError> {
    validate_subscription_url(url)?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("txt.tmp");
    std::fs::write(&tmp, format!("{}\n", url.trim()))?;
    set_mode(&tmp, 0o600)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

/// Accept a plain http(s) subscription URL or a `clash://install-config`
/// link, which many providers hand out for one-click import. Returns the
/// plain URL that the installer stores and downloads.
pub fn normalize_subscription_url(input: &str) -> Result<String, ServiceError> {
    let input = input.trim();
    let url = match input.strip_prefix("clash://install-config") {
        Some(rest) => {
            let query = rest
                .strip_prefix('?')
                .or_else(|| rest.strip_prefix("/?"))
                .ok_or_else(|| {
                    ServiceError::Subscription("Clash 导入链接缺少订阅参数".to_string())
                })?;
            let value = query
                .split('&')
                .find_map(|pair| pair.strip_prefix("url="))
                .ok_or_else(|| {
                    ServiceError::Subscription("Clash 导入链接缺少 url 参数".to_string())
                })?;
            percent_decode(value)?
        }
        None => input.to_string(),
    };
    validate_subscription_url(&url)?;
    Ok(url)
}

fn percent_decode(input: &str) -> Result<String, ServiceError> {
    fn invalid() -> ServiceError {
        ServiceError::Subscription("Clash 导入链接的 url 编码无效".to_string())
    }

    let bytes = input.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            let high = bytes.get(index + 1).and_then(|byte| hex_digit(*byte));
            let low = bytes.get(index + 2).and_then(|byte| hex_digit(*byte));
            let (Some(high), Some(low)) = (high, low) else {
                return Err(invalid());
            };
            decoded.push(high * 16 + low);
            index += 3;
        } else {
            decoded.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8(decoded).map_err(|_| invalid())
}

fn hex_digit(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

pub fn validate_subscription_url(url: &str) -> Result<(), ServiceError> {
    let url = url.trim();
    if url.is_empty() {
        return Err(ServiceError::Subscription("订阅地址为空".to_string()));
    }
    if url.len() > 4096 {
        return Err(ServiceError::Subscription("订阅地址过长".to_string()));
    }
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return Err(ServiceError::Subscription(
            "订阅地址必须以 http:// 或 https:// 开头".to_string(),
        ));
    }
    if url.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(ServiceError::Subscription(
            "订阅地址包含空白或控制字符".to_string(),
        ));
    }
    Ok(())
}

/// Persist the generated options for the daily updater.
pub fn write_options(paths: &ServicePaths, options: &ConfigOptions) -> Result<(), ServiceError> {
    write_private_json(&paths.options_path(), options)
}

/// Write an options request for `miaoctl reconfigure`; the file is user-private
/// and is read by the root helper.
pub fn write_options_file(options: &ConfigOptions) -> Result<PathBuf, ServiceError> {
    let path = crate::paths::user_data_dir().join("reconfigure-options.json");
    write_private_json(&path, options)?;
    Ok(path)
}

/// Rebuild with new rules/ports without changing the subscription URL. Used by
/// the settings panel when the user edits custom DIRECT rules.
pub fn reconfigure(
    paths: &ServicePaths,
    options: &ConfigOptions,
    core: &Path,
    api_url: &str,
    secret: Option<&str>,
) -> Result<SubscriptionStatus, ServiceError> {
    write_options(paths, options)?;
    update_subscription(paths, options, core, api_url, secret)
}

fn write_private_json<T: Serialize>(path: &Path, value: &T) -> Result<(), ServiceError> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_vec_pretty(value)?)?;
    set_mode(&tmp, 0o600)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

/// Download, build, validate, compare, hot-reload and persist.
///
/// Runs as root from `io.github.kkoshin.miao.subscription`. The URL comes from the
/// root-owned file, never from user input.
pub fn update_subscription(
    paths: &ServicePaths,
    options: &ConfigOptions,
    core: &Path,
    api_url: &str,
    secret: Option<&str>,
) -> Result<SubscriptionStatus, ServiceError> {
    let result = update_inner(paths, options, core, api_url, secret);
    let status = match &result {
        Ok(status) => status.clone(),
        Err(error) => SubscriptionStatus {
            checked_at_unix: now_unix(),
            success: false,
            changed: false,
            error: Some(error.to_string()),
        },
    };
    // Status is best-effort; a full disk should not hide the real error.
    let _ = status.write(&paths.last_update_path());

    result
}

fn update_inner(
    paths: &ServicePaths,
    options: &ConfigOptions,
    core: &Path,
    api_url: &str,
    secret: Option<&str>,
) -> Result<SubscriptionStatus, ServiceError> {
    let url = read_subscription_url(&paths.subscription_url_path())?;
    let subscription = download_subscription(&url)?;
    let config = build_subscription_config(&subscription.bytes, options)?;

    std::fs::create_dir_all(paths.tmp_dir())?;
    set_mode(&paths.tmp_dir(), 0o700)?;
    let temporary = paths.tmp_dir().join("config.yaml.new");
    std::fs::write(&temporary, &config)?;
    set_mode(&temporary, 0o600)?;

    if let Err(error) = validate_config(core, &paths.root, &temporary) {
        let _ = std::fs::remove_file(&temporary);
        return Err(error);
    }

    let changed = std::fs::read(paths.config_path())
        .map(|old| old != config)
        .unwrap_or(true);

    if changed {
        let client = miao_core::MiaoClient::new(api_url)?.with_secret(secret.map(str::to_string));
        if let Err(error) = client.reload_config(&config) {
            let _ = std::fs::remove_file(&temporary);
            return Err(ServiceError::Subscription(format!("热加载失败：{error}")));
        }
        std::fs::rename(&temporary, paths.config_path())?;
        set_mode(&paths.config_path(), 0o600)?;
    } else {
        let _ = std::fs::remove_file(&temporary);
    }

    match &subscription.quota {
        // Best effort: quota display must not fail the subscription update.
        Some(quota) => {
            let _ = quota.write(&paths.quota_path());
        }
        None => {
            let _ = std::fs::remove_file(paths.quota_path());
        }
    }

    Ok(SubscriptionStatus {
        checked_at_unix: now_unix(),
        success: true,
        changed,
        error: None,
    })
}

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

/// Prefer IPv4 when a host publishes both records. Some networks have broken
/// IPv6 connectivity; without this a subscription download can hang after the
/// TCP connection succeeds but no data arrives.
fn ipv4_first_resolver(netloc: &str) -> std::io::Result<Vec<std::net::SocketAddr>> {
    use std::net::ToSocketAddrs as _;
    let mut addresses: Vec<std::net::SocketAddr> = netloc.to_socket_addrs()?.collect();
    sort_ipv4_first(&mut addresses);
    Ok(addresses)
}

fn sort_ipv4_first(addresses: &mut [std::net::SocketAddr]) {
    addresses.sort_by_key(|address| match address {
        std::net::SocketAddr::V4(_) => 0,
        std::net::SocketAddr::V6(_) => 1,
    });
}

fn set_mode(path: &Path, mode: u32) -> Result<(), ServiceError> {
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_unsafe_subscription_urls() {
        assert!(validate_subscription_url("https://example.test/sub").is_ok());
        assert!(validate_subscription_url("https://example.test/a b").is_err());
        assert!(validate_subscription_url("file:///etc/passwd").is_err());
        assert!(validate_subscription_url("").is_err());
    }

    #[test]
    fn normalizes_clash_install_links() {
        assert_eq!(
            normalize_subscription_url(
                "clash://install-config?url=https%3A%2F%2Fexample.test%2Fsub%3Ftoken%3Dabc"
            )
            .expect("normalized"),
            "https://example.test/sub?token=abc"
        );
        assert_eq!(
            normalize_subscription_url(
                "clash://install-config/?url=https%3A%2F%2Fexample.test%2Fsub"
            )
            .expect("normalized"),
            "https://example.test/sub"
        );
        assert_eq!(
            normalize_subscription_url("https://example.test/sub").expect("unchanged"),
            "https://example.test/sub"
        );
        assert!(normalize_subscription_url("clash://install-config?name=x").is_err());
        assert!(
            normalize_subscription_url("clash://install-config?url=file%3A%2F%2F%2Fetc%2Fpasswd")
                .is_err()
        );
    }

    #[test]
    fn parses_subscription_userinfo_header() {
        let quota = parse_subscription_userinfo(
            "upload=842603532; download=741656272; total=322122547200; expire=1798518391",
        )
        .expect("quota");
        assert_eq!(quota.upload, 842_603_532);
        assert_eq!(quota.download, 741_656_272);
        assert_eq!(quota.total, 322_122_547_200);
        assert_eq!(quota.expire, Some(1_798_518_391));

        let view = quota.to_quota();
        let remaining = view.remaining.expect("remaining amount");
        assert_eq!(remaining.unit, "GB");
        assert!((remaining.value - 298.52).abs() < 0.01);

        assert!(parse_subscription_userinfo("").is_none());
        assert!(parse_subscription_userinfo("foo=bar").is_none());
    }

    #[test]
    fn subscription_quota_round_trips() {
        let dir = std::env::temp_dir().join(format!("miao-service-quota-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("quota.json");
        let quota = SubscriptionQuota {
            upload: 1,
            download: 2,
            total: 100,
            expire: Some(123),
            checked_at_unix: 456,
        };
        quota.write(&path).unwrap();
        assert_eq!(SubscriptionQuota::read(&path), Some(quota));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn subscription_status_round_trips() {
        let dir = std::env::temp_dir().join(format!("miao-service-status-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("last-update.json");
        let status = SubscriptionStatus {
            checked_at_unix: 123,
            success: true,
            changed: false,
            error: None,
        };
        status.write(&path).unwrap();
        let loaded = SubscriptionStatus::read(&path).unwrap();
        assert_eq!(loaded.checked_at_unix, 123);
        assert!(loaded.success);
        assert!(!loaded.changed);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn resolver_prefers_ipv4() {
        use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

        let mut addresses = vec![
            SocketAddr::new(IpAddr::V6(Ipv6Addr::LOCALHOST), 443),
            SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 443),
        ];
        sort_ipv4_first(&mut addresses);
        assert!(addresses[0].is_ipv4());
    }
}
