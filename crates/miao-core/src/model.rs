//! Raw meow/Clash API models and the normalized snapshot used by the UI.

use std::collections::{BTreeMap, BTreeSet};
use std::time::SystemTime;

use serde::Deserialize;

use crate::quota::{Quota, is_info_node, parse_quota};

/// The primary selector of this subscription. It is preferred as the landing
/// group when it exists.
pub const PRIMARY_GROUP: &str = "节点选择";

#[derive(Debug, Clone, Deserialize, Default)]
pub struct ProxiesResponse {
    #[serde(default)]
    pub proxies: BTreeMap<String, RawProxy>,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct RawProxy {
    #[serde(default)]
    pub name: String,
    #[serde(rename = "type", default)]
    pub kind: String,
    #[serde(default)]
    pub now: Option<String>,
    /// Present only for policy groups.
    #[serde(default)]
    pub all: Option<Vec<String>>,
    #[serde(default)]
    pub history: Vec<DelaySample>,
    #[serde(default)]
    pub alive: Option<bool>,
    /// Last delay as reported by the API, when present.
    #[serde(default)]
    pub delay: Option<u32>,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct DelaySample {
    #[serde(default)]
    pub delay: u32,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct VersionInfo {
    #[serde(default)]
    pub version: String,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct ConfigResponse {
    #[serde(default)]
    pub mode: String,
}

/// A group type reported by the Clash-compatible API.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GroupKind {
    Selector,
    UrlTest,
    Fallback,
    LoadBalance,
    Relay,
    Other(String),
}

impl GroupKind {
    pub fn from_api(kind: &str) -> Self {
        match kind.to_ascii_lowercase().as_str() {
            "selector" => Self::Selector,
            "urltest" | "url-test" => Self::UrlTest,
            "fallback" => Self::Fallback,
            "loadbalance" | "load-balance" => Self::LoadBalance,
            "relay" => Self::Relay,
            _ => Self::Other(kind.to_string()),
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            Self::Selector => "手动选择",
            Self::UrlTest => "自动测速",
            Self::Fallback => "故障转移",
            Self::LoadBalance => "负载均衡",
            Self::Relay => "链式代理",
            Self::Other(_) => "代理组",
        }
    }

    pub fn is_automatic(&self) -> bool {
        matches!(self, Self::UrlTest | Self::Fallback | Self::LoadBalance)
    }
}

/// A proxy or policy group normalized from the API.
#[derive(Debug, Clone)]
pub struct ProxyInfo {
    pub name: String,
    pub kind: String,
    pub group_kind: Option<GroupKind>,
    pub now: Option<String>,
    /// Only for groups; already filtered of subscription metadata nodes.
    pub members: Vec<String>,
    pub latency: Option<u32>,
    pub alive: Option<bool>,
}

impl ProxyInfo {
    pub fn is_group(&self) -> bool {
        self.group_kind.is_some()
    }

    /// Only Selector groups accept a manual member choice in this viewer.
    /// URLTest/Fallback/LoadBalance groups are managed by the meow core.
    pub fn is_selector(&self) -> bool {
        matches!(self.group_kind, Some(GroupKind::Selector))
    }

    pub fn is_builtin(&self) -> bool {
        is_builtin_node(&self.name)
    }
}

pub fn is_builtin_node(name: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    matches!(upper.as_str(), "DIRECT" | "REJECT" | "REJECT-DROP" | "PASS")
}

#[derive(Debug, Clone)]
pub struct Snapshot {
    pub proxies: BTreeMap<String, ProxyInfo>,
    pub quota: Option<Quota>,
    pub version: Option<String>,
    pub mode: Option<String>,
    pub fetched_at: SystemTime,
}

impl Snapshot {
    pub fn from_api(
        response: ProxiesResponse,
        version: Option<String>,
        mode: Option<String>,
        fetched_at: SystemTime,
    ) -> Self {
        let ProxiesResponse { proxies: raw } = response;

        let quota = parse_quota(
            raw.values()
                .map(|proxy| proxy.name.as_str())
                .filter(|name| is_info_node(name)),
        );

        let mut proxies = BTreeMap::new();
        for (name, proxy) in raw {
            if is_info_node(&name) {
                continue;
            }

            let is_group = proxy.all.is_some()
                || matches!(
                    proxy.kind.to_ascii_lowercase().as_str(),
                    "selector"
                        | "urltest"
                        | "url-test"
                        | "fallback"
                        | "loadbalance"
                        | "load-balance"
                        | "relay"
                );
            let group_kind = is_group.then(|| GroupKind::from_api(&proxy.kind));
            // Keep every non-metadata member, even when `/proxies` does not
            // expose it directly. Provider-backed and unavailable members are
            // materialized as placeholders below.
            let members = proxy
                .all
                .unwrap_or_default()
                .into_iter()
                .filter(|member| !is_info_node(member))
                .collect();

            // Prefer the top-level delay. A present zero means a failed probe;
            // only fall back to history when the API omitted the field.
            let latency = match proxy.delay {
                Some(0) => None,
                Some(delay) => Some(delay),
                None => proxy
                    .history
                    .last()
                    .and_then(|sample| (sample.delay > 0).then_some(sample.delay)),
            };

            proxies.insert(
                name.clone(),
                ProxyInfo {
                    name,
                    kind: proxy.kind,
                    group_kind,
                    now: proxy.now.filter(|name| !is_info_node(name)),
                    members,
                    latency,
                    alive: proxy.alive,
                },
            );
        }

        // A Selector can reference provider-backed members that are not part
        // of `/proxies` in meow 0.30. Preserve them as selectable placeholders
        // instead of silently dropping them from the group.
        let placeholders: BTreeSet<String> = proxies
            .values()
            .filter(|proxy| proxy.is_group())
            .flat_map(|group| group.members.iter().cloned())
            .filter(|member| !proxies.contains_key(member))
            .collect();
        for name in placeholders {
            proxies.insert(
                name.clone(),
                ProxyInfo {
                    name,
                    kind: "Provider".to_string(),
                    group_kind: None,
                    now: None,
                    members: Vec::new(),
                    latency: None,
                    alive: None,
                },
            );
        }

        Self {
            proxies,
            quota,
            version,
            mode,
            fetched_at,
        }
    }

    pub fn proxy(&self, name: &str) -> Option<&ProxyInfo> {
        self.proxies.get(name)
    }

    pub fn group(&self, name: &str) -> Option<&ProxyInfo> {
        self.proxies.get(name).filter(|proxy| proxy.is_group())
    }

    pub fn groups(&self) -> impl Iterator<Item = &ProxyInfo> + '_ {
        self.proxies.values().filter(|proxy| proxy.is_group())
    }

    pub fn primary_group_name(&self) -> Option<String> {
        if self.group(PRIMARY_GROUP).is_some() {
            return Some(PRIMARY_GROUP.to_string());
        }

        let selectors: Vec<&ProxyInfo> = self
            .groups()
            .filter(|group| group.is_selector() && group.name != "GLOBAL")
            .collect();

        let preferred = selectors.iter().find(|group| {
            let lower = group.name.to_lowercase();
            group.name.contains("节点选择") || lower.contains("proxy") || lower.contains("select")
        });
        if let Some(group) = preferred.or_else(|| selectors.first()) {
            return Some(group.name.clone());
        }

        // GLOBAL is synthesized and should be the last resort: selecting nodes
        // there does not affect rule mode.
        self.groups()
            .find(|group| group.name != "GLOBAL")
            .or_else(|| self.groups().next())
            .map(|group| group.name.clone())
    }

    /// Follow a group's current selection through nested policy groups and
    /// return the complete chain, starting with the requested group.
    ///
    /// Example: `节点选择 -> 台湾-自动 -> 🇹🇼|台湾-直连`.
    pub fn resolve_chain(&self, group_name: &str) -> Vec<String> {
        let mut chain = vec![group_name.to_string()];
        let mut visited = BTreeSet::new();
        visited.insert(group_name.to_string());

        let mut current = self.group(group_name).and_then(|group| group.now.clone());
        for _ in 0..16 {
            let Some(name) = current else { break };
            if is_info_node(&name) || !visited.insert(name.clone()) {
                break;
            }
            chain.push(name.clone());

            current = self.group(&name).and_then(|group| group.now.clone());
        }

        chain
    }

    pub fn primary_chain(&self) -> Vec<String> {
        self.primary_group_name()
            .map(|name| self.resolve_chain(&name))
            .unwrap_or_default()
    }

    pub fn leaf_latency(&self, chain: &[String]) -> Option<u32> {
        chain
            .last()
            .and_then(|name| self.proxy(name))
            .and_then(|proxy| proxy.latency)
    }

    pub fn quota_age(&self) -> std::time::Duration {
        SystemTime::now()
            .duration_since(self.fetched_at)
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn response() -> ProxiesResponse {
        let json = serde_json::json!({
            "proxies": {
                "节点选择": {
                    "name": "节点选择",
                    "type": "Selector",
                    "now": "台湾-自动",
                    "all": ["台湾-自动", "🇭🇰|香港-IEPL 01", "剩余流量：4.5 GB"],
                    "history": []
                },
                "台湾-自动": {
                    "name": "台湾-自动",
                    "type": "URLTest",
                    "now": "🇹🇼|台湾-直连",
                    "all": ["🇹🇼|台湾-直连", "套餐到期：长期有效"],
                    "history": []
                },
                "🇹🇼|台湾-直连": {
                    "name": "🇹🇼|台湾-直连",
                    "type": "Trojan",
                    "history": [{"time": "2026-11-29T00:00:00Z", "delay": 88}]
                },
                "🇭🇰|香港-IEPL 01": {
                    "name": "🇭🇰|香港-IEPL 01",
                    "type": "Trojan",
                    "history": []
                },
                "剩余流量：4.5 GB": {"name": "剩余流量：4.5 GB", "type": "Trojan"},
                "套餐到期：长期有效": {"name": "套餐到期：长期有效", "type": "Trojan"}
            }
        });
        serde_json::from_value(json).unwrap()
    }

    #[test]
    fn normalizes_groups_and_filters_metadata_members() {
        let snapshot = Snapshot::from_api(response(), None, None, SystemTime::now());
        let primary = snapshot.group(PRIMARY_GROUP).unwrap();
        assert_eq!(primary.members, vec!["台湾-自动", "🇭🇰|香港-IEPL 01"]);
        assert!(snapshot.group("台湾-自动").unwrap().members.len() == 1);
        assert!(snapshot.proxy("剩余流量：4.5 GB").is_none());
        assert!(snapshot.quota.is_some());
    }

    #[test]
    fn resolves_nested_selection() {
        let snapshot = Snapshot::from_api(response(), None, None, SystemTime::now());
        assert_eq!(
            snapshot.primary_chain(),
            vec!["节点选择", "台湾-自动", "🇹🇼|台湾-直连"]
        );
        assert_eq!(snapshot.leaf_latency(&snapshot.primary_chain()), Some(88));
    }

    #[test]
    fn chain_guard_stops_cycles() {
        let mut snapshot = Snapshot::from_api(response(), None, None, SystemTime::now());
        if let Some(group) = snapshot.proxies.get_mut("台湾-自动") {
            group.now = Some("节点选择".into());
        }
        assert_eq!(snapshot.resolve_chain("节点选择").len(), 2);
        assert_eq!(snapshot.resolve_chain("台湾-自动").len(), 2);
    }

    #[test]
    fn mixed_metadata_nodes_are_filtered_and_parsed() {
        let response: ProxiesResponse = serde_json::from_value(serde_json::json!({
            "proxies": {
                "节点选择": {
                    "name": "节点选择", "type": "Selector", "now": "🇭🇰|香港-IEPL 01",
                    "all": [
                        "🇭🇰|香港-IEPL 01", "官网专线 01",
                        "剩余额：4.5 GB", "到期：2027-01-05",
                        "Used Traffic: 20 GB", "Total Traffic: 100 GB",
                        "Traffic Reset: 2026-12-01", "官网：example.com"
                    ]
                },
                "🇭🇰|香港-IEPL 01": {
                    "name": "🇭🇰|香港-IEPL 01", "type": "Trojan",
                    "history": [{"TIME": "2026-11-29T00:00:00Z", "delay": 0}]
                },
                "官网专线 01": {"name": "官网专线 01", "type": "Trojan"},
                "剩余额：4.5 GB": {"name": "剩余额：4.5 GB", "type": "Trojan"},
                "到期：2027-01-05": {"name": "到期：2027-01-05", "type": "Trojan"},
                "Used Traffic: 20 GB": {"name": "Used Traffic: 20 GB", "type": "Trojan"},
                "Total Traffic: 100 GB": {"name": "Total Traffic: 100 GB", "type": "Trojan"},
                "Traffic Reset: 2026-12-01": {"name": "Traffic Reset: 2026-12-01", "type": "Trojan"},
                "官网：example.com": {"name": "官网：example.com", "type": "Trojan"}
            }
        }))
        .unwrap();
        let snapshot = Snapshot::from_api(response, None, None, SystemTime::now());

        let quota = snapshot.quota.as_ref().unwrap();
        assert_eq!(quota.remaining.as_ref().unwrap().to_string(), "4.5 GB");
        assert!(matches!(quota.expiry, Some(crate::quota::Expiry::Date(_))));
        assert!(snapshot.proxy("官网专线 01").is_some());
        for name in [
            "剩余额：4.5 GB",
            "到期：2027-01-05",
            "Used Traffic: 20 GB",
            "Total Traffic: 100 GB",
            "Traffic Reset: 2026-12-01",
            "官网：example.com",
        ] {
            assert!(snapshot.proxy(name).is_none(), "{name} should be filtered");
        }
        assert_eq!(
            snapshot.group(PRIMARY_GROUP).unwrap().members,
            vec!["🇭🇰|香港-IEPL 01", "官网专线 01"]
        );
    }

    #[test]
    fn provider_backed_members_are_preserved() {
        let response: ProxiesResponse = serde_json::from_value(serde_json::json!({
            "proxies": {
                "节点选择": {
                    "name": "节点选择", "type": "Selector", "now": "Provider Node",
                    "all": ["Provider Node", "DIRECT"]
                },
                "DIRECT": {"name": "DIRECT", "type": "Direct"}
            }
        }))
        .unwrap();
        let snapshot = Snapshot::from_api(response, None, None, SystemTime::now());
        let group = snapshot.group(PRIMARY_GROUP).unwrap();
        assert_eq!(group.members, vec!["Provider Node", "DIRECT"]);
        let placeholder = snapshot.proxy("Provider Node").unwrap();
        assert_eq!(placeholder.kind, "Provider");
        assert!(placeholder.now.is_none());
    }

    #[test]
    fn primary_fallback_skips_global() {
        let response: ProxiesResponse = serde_json::from_value(serde_json::json!({
            "proxies": {
                "GLOBAL": {"name": "GLOBAL", "type": "Selector", "now": "DIRECT", "all": ["DIRECT"]},
                "Proxy": {"name": "Proxy", "type": "Selector", "now": "DIRECT", "all": ["DIRECT"]},
                "DIRECT": {"name": "DIRECT", "type": "Direct"}
            }
        }))
        .unwrap();
        let snapshot = Snapshot::from_api(response, None, None, SystemTime::now());
        assert_eq!(snapshot.primary_group_name().as_deref(), Some("Proxy"));

        let only_global: ProxiesResponse = serde_json::from_value(serde_json::json!({
            "proxies": {
                "GLOBAL": {"name": "GLOBAL", "type": "Selector", "now": "DIRECT", "all": ["DIRECT"]},
                "DIRECT": {"name": "DIRECT", "type": "Direct"}
            }
        }))
        .unwrap();
        let snapshot = Snapshot::from_api(only_global, None, None, SystemTime::now());
        assert_eq!(snapshot.primary_group_name().as_deref(), Some("GLOBAL"));
    }

    #[test]
    fn only_selector_groups_are_manual() {
        let snapshot = Snapshot::from_api(response(), None, None, SystemTime::now());
        assert!(snapshot.group(PRIMARY_GROUP).unwrap().is_selector());
        assert!(!snapshot.group("台湾-自动").unwrap().is_selector());
    }

    #[test]
    fn identifies_builtins() {
        assert!(is_builtin_node("DIRECT"));
        assert!(is_builtin_node("REJECT-DROP"));
        assert!(!is_builtin_node("🇺🇸|美国-IEPL 01"));
    }
}
