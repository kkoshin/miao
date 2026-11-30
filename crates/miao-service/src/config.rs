//! Rust port of meow-headless' `build-config.rb` (`MEOW=1` profile).
//!
//! The builder takes a Clash-format subscription, applies the fixed runtime
//! settings used by the managed core, injects region-scoped url-test groups,
//! and returns YAML that `meow -t` accepts.
//!
//! The reference Ruby implementation lives in the test fixtures; it is not a
//! runtime dependency.

use std::collections::HashSet;

use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

const DELAY_TEST_URL: &str = "https://www.gstatic.com/generate_204";

const TUN_YAML: &str = r#"
enable: true
stack: lwip
auto-route: true
dns-hijack:
  - any:53
mtu: 1500
inet6-address: fdfe:dcba:9876::1/126
"#;

const DNS_YAML: &str = r#"
enable: true
ipv6: true
default-nameserver:
  - 223.5.5.5
  - 119.29.29.29
enhanced-mode: fake-ip
fake-ip-range: 198.18.0.1/16
fake-ip-range6: 2001:2::0/64
use-hosts: true
nameserver:
  - 223.5.5.5
  - 119.29.29.29
  - https://223.5.5.5/dns-query
  - https://120.53.53.53/dns-query
  - https://dns.alidns.com/dns-query
  - https://doh.pub/dns-query
proxy-server-nameserver:
  - 223.5.5.5
  - 119.29.29.29
  - https://223.5.5.5/dns-query
  - https://120.53.53.53/dns-query
  - https://dns.alidns.com/dns-query
  - https://doh.pub/dns-query
"#;

/// Runtime settings for the generated meow config.
///
/// `Default` mirrors the current meow-headless setup, except that
/// `direct_rules` is empty: personal rules must be passed in explicitly so
/// they never become part of a public build.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ConfigOptions {
    pub mixed_port: u16,
    pub api_port: u16,
    pub primary_group: String,
    pub auto_group: String,
    pub direct_rules: Vec<String>,
    pub regions: Vec<RegionRule>,
    /// Keep going when `primary_group` is missing. Region-group injection is
    /// skipped in that case; this makes third-party subscriptions usable.
    pub allow_missing_groups: bool,
    pub log_level: String,
}

impl Default for ConfigOptions {
    fn default() -> Self {
        Self {
            mixed_port: 7890,
            api_port: 9090,
            primary_group: "节点选择".to_string(),
            auto_group: "自动选择".to_string(),
            direct_rules: Vec::new(),
            regions: vec![
                RegionRule::new("香港", r"香港|HK|Hong ?Kong"),
                RegionRule::new("台湾", r"台湾|台灣|TW|Taiwan"),
                RegionRule::new("日本", r"日本|JP|Japan"),
                RegionRule::new("新加坡", r"新加坡|狮城|SG|Singapore"),
                RegionRule::new("美国", r"美国|US|United States|洛杉矶|圣何塞|西雅图"),
                RegionRule::new("韩国", r"韩国|KR|Korea|首尔"),
            ],
            allow_missing_groups: false,
            log_level: "warning".to_string(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RegionRule {
    pub label: String,
    pub pattern: String,
}

impl RegionRule {
    pub fn new(label: impl Into<String>, pattern: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            pattern: pattern.into(),
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("源文件不是 YAML 映射")]
    NotMapping,
    #[error("源文件不是 UTF-8 文本")]
    Utf8(#[from] std::str::Utf8Error),
    #[error("YAML 解析失败：{0}")]
    Yaml(#[from] serde_saphyr::Error),
    #[error("YAML 序列化失败：{0}")]
    YamlSerialize(#[from] serde_saphyr::SerializeError),
    #[error("源文件没有 rules")]
    NoRules,
    #[error("源文件没有 proxies")]
    NoProxies,
    #[error("源文件没有 proxy-groups")]
    NoProxyGroups,
    #[error("源文件没有代理组：{0}")]
    MissingGroup(String),
    #[error("代理组 {group} 格式无效：{reason}")]
    InvalidGroup { group: String, reason: String },
    #[error("区域规则 {label} 的正则无效：{error}")]
    InvalidRegionPattern { label: String, error: regex::Error },
}

/// Build a meow config from a Clash-format subscription.
pub fn build_config(input: &[u8], options: &ConfigOptions) -> Result<Vec<u8>, ConfigError> {
    let source = std::str::from_utf8(input)?;
    let mut value: Value = serde_saphyr::from_str(source)?;
    let map = value.as_object_mut().ok_or(ConfigError::NotMapping)?;

    apply_fixed_settings(map, options);
    map.insert("tun".to_string(), static_yaml(TUN_YAML));
    map.insert("dns".to_string(), static_yaml(DNS_YAML));
    apply_rules(map, options)?;

    let node_names = collect_node_names(map)?;
    {
        let groups = map
            .get_mut("proxy-groups")
            .and_then(Value::as_array_mut)
            .ok_or(ConfigError::NoProxyGroups)?;
        if groups.is_empty() {
            return Err(ConfigError::NoProxyGroups);
        }
        tune_auto_group(groups, options)?;
        inject_region_groups(groups, &node_names, options)?;
    }

    apply_meow_profile(map, options);
    let yaml = serde_saphyr::to_string(&value)?;
    Ok(yaml.into_bytes())
}

fn apply_fixed_settings(map: &mut Map<String, Value>, options: &ConfigOptions) {
    map.insert("mode".to_string(), Value::String("rule".to_string()));
    map.insert("mixed-port".to_string(), number(options.mixed_port));
    map.insert("allow-lan".to_string(), Value::Bool(false));
    map.insert("bind-address".to_string(), Value::String("*".to_string()));
    map.insert(
        "log-level".to_string(),
        Value::String("warning".to_string()),
    );
    map.insert("ipv6".to_string(), Value::Bool(true));
    map.insert(
        "external-controller".to_string(),
        Value::String(format!("127.0.0.1:{}", options.api_port)),
    );
    map.insert("secret".to_string(), Value::String(String::new()));
    map.insert("unified-delay".to_string(), Value::Bool(true));

    for key in [
        "port",
        "socks-port",
        "redir-port",
        "tproxy-port",
        "external-controller-unix",
        "external-controller-cors",
    ] {
        map.remove(key);
    }

    let profile = map
        .entry("profile".to_string())
        .or_insert_with(|| Value::Object(Map::new()));
    if !profile.is_object() {
        *profile = Value::Object(Map::new());
    }
    profile
        .as_object_mut()
        .expect("profile was just made into an object")
        .insert("store-selected".to_string(), Value::Bool(true));
}

fn apply_rules(map: &mut Map<String, Value>, options: &ConfigOptions) -> Result<(), ConfigError> {
    let rules = map
        .get("rules")
        .and_then(Value::as_array)
        .ok_or(ConfigError::NoRules)?;
    let direct: HashSet<&str> = options.direct_rules.iter().map(String::as_str).collect();

    let mut combined: Vec<Value> = options
        .direct_rules
        .iter()
        .cloned()
        .map(Value::String)
        .collect();
    for rule in rules {
        if rule.as_str().is_some_and(|rule| direct.contains(rule)) {
            continue;
        }
        combined.push(rule.clone());
    }

    map.insert("rules".to_string(), Value::Array(combined));
    Ok(())
}

fn collect_node_names(map: &Map<String, Value>) -> Result<Vec<String>, ConfigError> {
    let proxies = map
        .get("proxies")
        .and_then(Value::as_array)
        .ok_or(ConfigError::NoProxies)?;
    if proxies.is_empty() {
        return Err(ConfigError::NoProxies);
    }

    Ok(proxies
        .iter()
        .filter_map(|proxy| proxy.get("name").and_then(Value::as_str))
        .filter(|name| !is_info_node(name))
        .map(str::to_owned)
        .collect())
}

fn tune_auto_group(groups: &mut [Value], options: &ConfigOptions) -> Result<(), ConfigError> {
    let Some(index) = group_index(groups, &options.auto_group) else {
        return Ok(());
    };
    let group = groups[index]
        .as_object_mut()
        .ok_or_else(|| ConfigError::InvalidGroup {
            group: options.auto_group.clone(),
            reason: "不是映射".to_string(),
        })?;

    group.insert("url".to_string(), Value::String(DELAY_TEST_URL.to_string()));
    group.insert("interval".to_string(), Value::from(600u64));
    group.insert("tolerance".to_string(), Value::from(50u64));
    group.insert("lazy".to_string(), Value::Bool(true));
    if let Some(Value::Array(proxies)) = group.get_mut("proxies") {
        proxies.retain(|proxy| !proxy.as_str().is_some_and(is_info_node));
    }
    Ok(())
}

fn inject_region_groups(
    groups: &mut Vec<Value>,
    node_names: &[String],
    options: &ConfigOptions,
) -> Result<(), ConfigError> {
    if group_index(groups, &options.primary_group).is_none() {
        if options.allow_missing_groups {
            return Ok(());
        }
        return Err(ConfigError::MissingGroup(options.primary_group.clone()));
    }

    let existing: HashSet<String> = groups
        .iter()
        .filter_map(|group| group.get("name").and_then(Value::as_str).map(str::to_owned))
        .collect();

    let mut new_groups = Vec::new();
    for region in &options.regions {
        let regex =
            Regex::new(&region.pattern).map_err(|error| ConfigError::InvalidRegionPattern {
                label: region.label.clone(),
                error,
            })?;
        let members: Vec<Value> = node_names
            .iter()
            .filter(|name| regex.is_match(name))
            .cloned()
            .map(Value::String)
            .collect();
        if members.len() < 2 {
            continue;
        }

        let name = format!("{}-自动", region.label);
        if existing.contains(&name) {
            continue;
        }

        let mut group = Map::new();
        group.insert("name".to_string(), Value::String(name));
        group.insert("type".to_string(), Value::String("url-test".to_string()));
        group.insert("proxies".to_string(), Value::Array(members));
        group.insert("url".to_string(), Value::String(DELAY_TEST_URL.to_string()));
        group.insert("interval".to_string(), Value::from(300u64));
        group.insert("tolerance".to_string(), Value::from(50u64));
        group.insert("lazy".to_string(), Value::Bool(true));
        new_groups.push(Value::Object(group));
    }

    if new_groups.is_empty() {
        return Ok(());
    }

    let new_names: Vec<Value> = new_groups
        .iter()
        .filter_map(|group| group.get("name").cloned())
        .collect();
    groups.splice(0..0, new_groups);

    let Some(primary_index) = group_index(groups, &options.primary_group) else {
        return Ok(());
    };
    let Some(primary) = groups[primary_index].as_object_mut() else {
        return Ok(());
    };

    let mut combined = new_names;
    match primary.get("proxies").cloned() {
        Some(Value::Array(items)) => combined.extend(items),
        Some(Value::String(item)) => combined.push(Value::String(item)),
        Some(Value::Null) | None => {}
        Some(other) => combined.push(other),
    }
    primary.insert("proxies".to_string(), Value::Array(combined));
    Ok(())
}

fn apply_meow_profile(map: &mut Map<String, Value>, options: &ConfigOptions) {
    map.insert("tun".to_string(), static_yaml(TUN_YAML));
    if let Some(dns) = map.get_mut("dns").and_then(Value::as_object_mut) {
        dns.remove("ipv6");
        dns.insert(
            "listen".to_string(),
            Value::String("127.0.0.1:1053".to_string()),
        );
    }
    map.insert("ipv6".to_string(), Value::Bool(true));
    map.insert("max-connections".to_string(), Value::from(4096u64));

    let log_level = if options.log_level.trim().is_empty() {
        "warning"
    } else {
        options.log_level.as_str()
    };
    map.insert(
        "log-level".to_string(),
        Value::String(log_level.to_string()),
    );
}

fn group_index(groups: &[Value], name: &str) -> Option<usize> {
    groups
        .iter()
        .position(|group| group.get("name").and_then(Value::as_str) == Some(name))
}

fn is_info_node(name: &str) -> bool {
    name.contains("剩余流量") || name.contains("套餐到期")
}

fn static_yaml(yaml: &str) -> Value {
    serde_saphyr::from_str(yaml).expect("static YAML blocks must stay valid")
}

fn number(value: u16) -> Value {
    Value::from(u64::from(value))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognises_subscription_info_nodes() {
        assert!(is_info_node("剩余流量：4.5 GB"));
        assert!(is_info_node("套餐到期：长期有效"));
        assert!(!is_info_node("香港-IEPL 01"));
    }
}
