//! Pure selection policy shared by the desktop UI, `meowctl proxy` and any
//! future agent integration.
//!
//! The rules intentionally mirror the UI: only Selector groups accept a manual
//! choice, subscription metadata entries are never selectable, automatic
//! groups stay under the core's control, and a resolved node must belong to
//! the selected group.

use std::collections::BTreeMap;
use std::fmt;

use crate::model::{ProxyInfo, Snapshot, is_builtin_node};
use crate::quota::is_info_node;
use crate::region::region_matches;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SwitchTarget {
    /// An exact member name. May be a node or a nested policy group.
    Node(String),
    /// A region query (`TW`, `台湾`, `taiwan`); refused when ambiguous.
    Region(String),
    /// The lowest-latency selectable leaf in the group.
    Fastest,
    /// The lowest-latency selectable leaf inside a region.
    FastestInRegion(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Selection {
    pub group: String,
    pub node: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SwitchError {
    GroupNotFound(String),
    ReadOnlyGroup {
        group: String,
        kind: String,
    },
    NodeNotInGroup {
        group: String,
        node: String,
    },
    InfoNode(String),
    NoMatch {
        group: String,
        query: String,
    },
    Ambiguous {
        group: String,
        query: String,
        candidates: Vec<String>,
    },
    NoLatency {
        group: String,
        query: Option<String>,
    },
}

impl SwitchError {
    /// Stable identifier for JSON error payloads and agent tooling.
    pub fn code(&self) -> &'static str {
        match self {
            Self::GroupNotFound(_) => "group_not_found",
            Self::ReadOnlyGroup { .. } => "read_only_group",
            Self::NodeNotInGroup { .. } => "node_not_in_group",
            Self::InfoNode(_) => "info_node",
            Self::NoMatch { .. } => "no_match",
            Self::Ambiguous { .. } => "ambiguous",
            Self::NoLatency { .. } => "no_latency",
        }
    }
}

impl fmt::Display for SwitchError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::GroupNotFound(group) => write!(formatter, "找不到代理组 {group}"),
            Self::ReadOnlyGroup { group, kind } => write!(
                formatter,
                "代理组 {group}（{kind}）由内核管理，只能在手动选择组中切换"
            ),
            Self::NodeNotInGroup { group, node } => {
                write!(formatter, "节点 {node} 不在代理组 {group} 中")
            }
            Self::InfoNode(node) => {
                write!(formatter, "不能用订阅信息节点 {node} 作为代理节点")
            }
            Self::NoMatch { group, query } => {
                write!(formatter, "代理组 {group} 中没有匹配 {query} 的节点")
            }
            Self::Ambiguous {
                group,
                query,
                candidates,
            } => {
                write!(
                    formatter,
                    "代理组 {group} 中有 {} 个节点匹配 {query}：{}（请使用精确节点名或 --fastest）",
                    candidates.len(),
                    candidates_preview(candidates)
                )
            }
            Self::NoLatency { group, query } => match query {
                Some(query) => write!(
                    formatter,
                    "代理组 {group} 中 {query} 区域没有可用的延迟数据；请先运行 meowctl proxy test --group {group}"
                ),
                None => write!(
                    formatter,
                    "代理组 {group} 中没有可用的延迟数据；请先运行 meowctl proxy test --group {group}"
                ),
            },
        }
    }
}

impl std::error::Error for SwitchError {}

fn candidates_preview(candidates: &[String]) -> String {
    const MAX: usize = 6;
    let mut preview = candidates
        .iter()
        .take(MAX)
        .cloned()
        .collect::<Vec<_>>()
        .join("、");
    if candidates.len() > MAX {
        preview.push_str(&format!(" 等 {} 个", candidates.len()));
    }
    preview
}

/// Check that a group exists and accepts a manual selection.
pub fn ensure_selector_group(snapshot: &Snapshot, group: &str) -> Result<(), SwitchError> {
    let info = snapshot
        .group(group)
        .ok_or_else(|| SwitchError::GroupNotFound(group.to_string()))?;
    ensure_selector(info)
}

/// Check a manual selection against the snapshot's rules.
pub fn validate_switch(snapshot: &Snapshot, group: &str, node: &str) -> Result<(), SwitchError> {
    ensure_selector_group(snapshot, group)?;
    let info = snapshot
        .group(group)
        .ok_or_else(|| SwitchError::GroupNotFound(group.to_string()))?;

    if is_info_node(node) {
        return Err(SwitchError::InfoNode(node.to_string()));
    }
    if !info.members.iter().any(|member| member == node) {
        return Err(SwitchError::NodeNotInGroup {
            group: group.to_string(),
            node: node.to_string(),
        });
    }
    Ok(())
}

/// Resolve a target to a concrete group member.
///
/// `latencies` optionally overrides the snapshot's latency values, which lets
/// `--test --fastest` select using a fresh group delay result.
pub fn resolve_switch(
    snapshot: &Snapshot,
    group: Option<&str>,
    target: &SwitchTarget,
    latencies: Option<&BTreeMap<String, u32>>,
) -> Result<Selection, SwitchError> {
    let group_name = group
        .map(str::trim)
        .filter(|group| !group.is_empty())
        .map(str::to_string)
        .or_else(|| snapshot.primary_group_name())
        .ok_or_else(|| SwitchError::GroupNotFound("当前没有可用的代理组".to_string()))?;
    let info = snapshot
        .group(&group_name)
        .ok_or_else(|| SwitchError::GroupNotFound(group_name.clone()))?;
    ensure_selector(info)?;

    let node = match target {
        SwitchTarget::Node(node) => {
            validate_switch(snapshot, &group_name, node)?;
            node.clone()
        }
        SwitchTarget::Region(query) => {
            let candidates = region_candidates(snapshot, info, query);
            match candidates.len() {
                0 => {
                    return Err(SwitchError::NoMatch {
                        group: group_name,
                        query: query.clone(),
                    });
                }
                1 => candidates.into_iter().next().unwrap_or_default(),
                _ => {
                    return Err(SwitchError::Ambiguous {
                        group: group_name,
                        query: query.clone(),
                        candidates,
                    });
                }
            }
        }
        SwitchTarget::Fastest => {
            let candidates = selectable_leaves(snapshot, info, None);
            pick_fastest(snapshot, &group_name, &candidates, None, latencies)?
        }
        SwitchTarget::FastestInRegion(query) => {
            let candidates = region_candidates(snapshot, info, query);
            if candidates.is_empty() {
                return Err(SwitchError::NoMatch {
                    group: group_name,
                    query: query.clone(),
                });
            }
            pick_fastest(
                snapshot,
                &group_name,
                &candidates,
                Some(query.as_str()),
                latencies,
            )?
        }
    };

    Ok(Selection {
        group: group_name,
        node,
    })
}

fn ensure_selector(info: &ProxyInfo) -> Result<(), SwitchError> {
    if info.is_selector() {
        return Ok(());
    }
    let kind = info
        .group_kind
        .as_ref()
        .map(|kind| kind.label().to_string())
        .unwrap_or_else(|| info.kind.clone());
    Err(SwitchError::ReadOnlyGroup {
        group: info.name.clone(),
        kind,
    })
}

fn selectable_leaves(snapshot: &Snapshot, info: &ProxyInfo, region: Option<&str>) -> Vec<String> {
    info.members
        .iter()
        .filter(|member| {
            !is_info_node(member)
                && !is_builtin_node(member)
                && snapshot
                    .proxy(member)
                    .is_some_and(|proxy| !proxy.is_group())
        })
        .filter(|member| region.is_none_or(|query| region_matches(member, query)))
        .cloned()
        .collect()
}

fn region_candidates(snapshot: &Snapshot, info: &ProxyInfo, query: &str) -> Vec<String> {
    selectable_leaves(snapshot, info, Some(query))
}

fn pick_fastest(
    snapshot: &Snapshot,
    group: &str,
    candidates: &[String],
    query: Option<&str>,
    latencies: Option<&BTreeMap<String, u32>>,
) -> Result<String, SwitchError> {
    let latency_of = |name: &str| -> Option<u32> {
        if let Some(values) = latencies {
            values.get(name).copied().filter(|delay| *delay > 0)
        } else {
            snapshot
                .proxy(name)
                .and_then(|proxy| proxy.latency)
                .filter(|delay| *delay > 0)
        }
    };

    let best = candidates
        .iter()
        .filter_map(|name| latency_of(name).map(|latency| (name.clone(), latency)))
        .min_by(|(left_name, left_delay), (right_name, right_delay)| {
            left_delay
                .cmp(right_delay)
                .then_with(|| left_name.cmp(right_name))
        });

    best.map(|(name, _)| name)
        .ok_or_else(|| SwitchError::NoLatency {
            group: group.to_string(),
            query: query.map(str::to_string),
        })
}

#[cfg(test)]
mod tests {
    use std::time::SystemTime;

    use super::*;
    use crate::model::ProxiesResponse;

    fn snapshot() -> Snapshot {
        let raw: ProxiesResponse = serde_json::from_value(serde_json::json!({
            "proxies": {
                "节点选择": {
                    "name": "节点选择", "type": "Selector", "now": "香港-IEPL 01",
                    "all": [
                        "台湾-自动", "香港-IEPL 01", "香港-IEPL 02",
                        "台湾-IEPL 01", "台湾-IEPL 02", "日本-IEPL 01",
                        "DIRECT", "剩余流量：4.5 GB"
                    ]
                },
                "台湾-自动": {
                    "name": "台湾-自动", "type": "URLTest", "now": "台湾-IEPL 01",
                    "all": ["台湾-IEPL 01", "台湾-IEPL 02"]
                },
                "香港-IEPL 01": {"name": "香港-IEPL 01", "type": "Trojan",
                    "history": [{"time": "2026-11-29T00:00:00Z", "delay": 40}]},
                "香港-IEPL 02": {"name": "香港-IEPL 02", "type": "Trojan",
                    "history": [{"time": "2026-11-29T00:00:00Z", "delay": 60}]},
                "台湾-IEPL 01": {"name": "台湾-IEPL 01", "type": "Trojan",
                    "history": [{"time": "2026-11-29T00:00:00Z", "delay": 88}]},
                "台湾-IEPL 02": {"name": "台湾-IEPL 02", "type": "Trojan",
                    "history": [{"time": "2026-11-29T00:00:00Z", "delay": 120}]},
                "日本-IEPL 01": {"name": "日本-IEPL 01", "type": "Trojan",
                    "history": [{"time": "2026-11-29T00:00:00Z", "delay": 70}]},
                "DIRECT": {"name": "DIRECT", "type": "Direct"},
                "剩余流量：4.5 GB": {"name": "剩余流量：4.5 GB", "type": "Trojan"}
            }
        }))
        .unwrap();
        Snapshot::from_api(raw, None, None, SystemTime::now())
    }

    #[test]
    fn accepts_members_of_selector_groups() {
        let snapshot = snapshot();
        assert!(validate_switch(&snapshot, "节点选择", "香港-IEPL 02").is_ok());
        assert!(validate_switch(&snapshot, "节点选择", "台湾-自动").is_ok());
    }

    #[test]
    fn rejects_automatic_groups_and_metadata_nodes() {
        let snapshot = snapshot();
        assert!(matches!(
            validate_switch(&snapshot, "台湾-自动", "台湾-IEPL 01"),
            Err(SwitchError::ReadOnlyGroup { .. })
        ));
        assert!(matches!(
            validate_switch(&snapshot, "节点选择", "剩余流量：4.5 GB"),
            Err(SwitchError::InfoNode(_))
        ));
        assert!(matches!(
            validate_switch(&snapshot, "节点选择", "不存在"),
            Err(SwitchError::NodeNotInGroup { .. })
        ));
    }

    #[test]
    fn resolves_exact_names_and_refuses_ambiguous_regions() {
        let snapshot = snapshot();
        let exact = resolve_switch(
            &snapshot,
            None,
            &SwitchTarget::Node("台湾-IEPL 02".into()),
            None,
        )
        .unwrap();
        assert_eq!(exact.group, "节点选择");
        assert_eq!(exact.node, "台湾-IEPL 02");

        let error =
            resolve_switch(&snapshot, None, &SwitchTarget::Region("TW".into()), None).unwrap_err();
        match error {
            SwitchError::Ambiguous { candidates, .. } => {
                assert_eq!(candidates.len(), 2);
                assert!(candidates.contains(&"台湾-IEPL 01".to_string()));
            }
            other => panic!("expected ambiguous, got {other:?}"),
        }
    }

    #[test]
    fn resolves_region_by_code_and_localized_name() {
        let snapshot = snapshot();
        let by_code = resolve_switch(
            &snapshot,
            None,
            &SwitchTarget::FastestInRegion("HK".into()),
            None,
        )
        .unwrap();
        assert_eq!(by_code.node, "香港-IEPL 01");

        let by_name = resolve_switch(
            &snapshot,
            None,
            &SwitchTarget::FastestInRegion("台湾".into()),
            None,
        )
        .unwrap();
        assert_eq!(by_name.node, "台湾-IEPL 01");
    }

    #[test]
    fn fastest_prefers_leaves_and_lowest_latency() {
        let snapshot = snapshot();
        let selection = resolve_switch(&snapshot, None, &SwitchTarget::Fastest, None).unwrap();
        assert_eq!(selection.node, "香港-IEPL 01");

        let mut fresh = BTreeMap::new();
        fresh.insert("台湾-IEPL 02".to_string(), 10);
        fresh.insert("台湾-IEPL 01".to_string(), 30);
        let selection = resolve_switch(
            &snapshot,
            None,
            &SwitchTarget::FastestInRegion("TW".into()),
            Some(&fresh),
        )
        .unwrap();
        assert_eq!(selection.node, "台湾-IEPL 02");
    }

    #[test]
    fn reports_missing_latency_and_unknown_regions() {
        let snapshot = snapshot();
        assert!(matches!(
            resolve_switch(&snapshot, None, &SwitchTarget::Region("US".into()), None),
            Err(SwitchError::NoMatch { .. })
        ));

        let mut empty = BTreeMap::new();
        empty.insert("台湾-IEPL 01".to_string(), 0);
        empty.insert("台湾-IEPL 02".to_string(), 0);
        assert!(matches!(
            resolve_switch(
                &snapshot,
                None,
                &SwitchTarget::FastestInRegion("TW".into()),
                Some(&empty)
            ),
            Err(SwitchError::NoLatency { .. })
        ));
    }

    #[test]
    fn error_codes_are_stable() {
        let snapshot = snapshot();
        let error = validate_switch(&snapshot, "台湾-自动", "台湾-IEPL 01").unwrap_err();
        assert_eq!(error.code(), "read_only_group");
        let error =
            resolve_switch(&snapshot, None, &SwitchTarget::Region("US".into()), None).unwrap_err();
        assert_eq!(error.code(), "no_match");
    }
}
