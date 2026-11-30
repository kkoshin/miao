//! UI-independent application state: group navigation, node filtering,
//! pending switches and traffic sampling. Keeping this layer free of GPUI
//! makes the behavior straightforward to test.

use std::collections::{BTreeMap, VecDeque};
use std::time::{Duration, Instant, SystemTime};

use crate::api::TrafficTotals;
use crate::model::{GroupKind, ProxyInfo, Snapshot, is_builtin_node};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SwitchRequest {
    pub group: String,
    pub node: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NodeRow {
    pub name: String,
    pub kind: String,
    pub group_kind: Option<GroupKind>,
    pub latency: Option<u32>,
    pub selected: bool,
    pub builtin: bool,
    pub alive: Option<bool>,
}

impl NodeRow {
    pub fn is_group(&self) -> bool {
        self.group_kind.is_some()
    }
}

#[derive(Debug, Clone)]
pub struct SidebarSection<'a> {
    pub title: &'static str,
    pub groups: Vec<&'a ProxyInfo>,
}

const LATENCY_OVERRIDE_TTL: Duration = Duration::from_secs(120);
const TRAFFIC_GAP_RESET: Duration = Duration::from_secs(30);

#[derive(Debug, Clone)]
pub struct TrafficState {
    pub down_total: u64,
    pub up_total: u64,
    pub down_speed: u64,
    pub up_speed: u64,
    pub down_history: VecDeque<u64>,
    pub available: bool,
    last_sample: Option<(Instant, u64, u64)>,
}

impl Default for TrafficState {
    fn default() -> Self {
        Self {
            down_total: 0,
            up_total: 0,
            down_speed: 0,
            up_speed: 0,
            down_history: VecDeque::with_capacity(60),
            available: false,
            last_sample: None,
        }
    }
}

impl TrafficState {
    pub const HISTORY_LEN: usize = 60;

    pub fn apply_totals(&mut self, down_total: u64, up_total: u64, now: Instant) {
        self.available = true;

        if let Some((last_at, last_down, last_up)) = self.last_sample {
            let elapsed = now.saturating_duration_since(last_at);
            if elapsed < Duration::from_millis(250) {
                // Keep the older baseline so bytes from this short interval are
                // included in the next real sample.
                self.down_total = down_total;
                self.up_total = up_total;
                return;
            }

            if elapsed > TRAFFIC_GAP_RESET {
                self.down_speed = 0;
                self.up_speed = 0;
            } else {
                let seconds = elapsed.as_secs_f64();
                self.down_speed = speed_between(last_down, down_total, seconds);
                self.up_speed = speed_between(last_up, up_total, seconds);
                self.down_history.push_back(self.down_speed);
                while self.down_history.len() > Self::HISTORY_LEN {
                    self.down_history.pop_front();
                }
            }
        }

        self.down_total = down_total;
        self.up_total = up_total;
        self.last_sample = Some((now, down_total, up_total));
    }

    /// Stop presenting the previous rates as live after a failed poll.
    pub fn mark_unavailable(&mut self) {
        self.available = false;
        self.down_speed = 0;
        self.up_speed = 0;
        self.last_sample = None;
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }
}

fn speed_between(previous: u64, current: u64, elapsed_seconds: f64) -> u64 {
    if current < previous || elapsed_seconds <= 0.0 {
        return 0;
    }
    (((current - previous) as f64) / elapsed_seconds).round() as u64
}

#[derive(Debug, Clone, Default)]
pub struct Model {
    pub snapshot: Option<Snapshot>,
    pub selected_group: Option<String>,
    pub search: String,
    /// The switch currently in flight. The row being switched shows a spinner.
    pub pending_switch: Option<SwitchRequest>,
    /// Latency results from an explicit group test. `None` means the node timed
    /// out, which is different from having no measurement.
    pub latency_overrides: BTreeMap<String, Option<u32>>,
    latency_override_at: Option<Instant>,
    pub testing_group: Option<String>,
    pub last_error: Option<String>,
    pub last_updated: Option<SystemTime>,
    pub connected: bool,
    pub traffic: TrafficState,
    pub traffic_error: Option<String>,
}

impl Model {
    pub fn apply_snapshot(&mut self, snapshot: Snapshot) {
        if self
            .latency_override_at
            .is_some_and(|at| at.elapsed() > LATENCY_OVERRIDE_TTL)
        {
            self.latency_overrides.clear();
            self.latency_override_at = None;
        }

        let selected_is_valid = self
            .selected_group
            .as_deref()
            .is_some_and(|name| snapshot.group(name).is_some());

        if !selected_is_valid {
            self.selected_group = snapshot.primary_group_name();
        }

        self.last_updated = Some(snapshot.fetched_at);
        self.connected = true;
        self.last_error = None;
        self.snapshot = Some(snapshot);
    }

    /// Reflect a successful PUT before the next snapshot arrives.
    pub fn apply_optimistic_selection(&mut self, group: &str, node: &str) {
        if let Some(snapshot) = self.snapshot.as_mut()
            && let Some(proxy) = snapshot.proxies.get_mut(group)
        {
            proxy.now = Some(node.to_string());
        }
    }

    pub fn apply_traffic(&mut self, result: Result<TrafficTotals, String>, now: Instant) {
        match result {
            Ok(totals) => {
                self.traffic_error = None;
                self.traffic
                    .apply_totals(totals.download, totals.upload, now);
            }
            Err(error) => {
                self.traffic_error = Some(error);
                self.traffic.mark_unavailable();
            }
        }
    }

    pub fn mark_disconnected(&mut self, message: impl Into<String>) {
        self.connected = false;
        self.last_error = Some(message.into());
    }

    pub fn clear_error(&mut self) {
        self.last_error = None;
    }

    pub fn is_initial_loading(&self) -> bool {
        self.snapshot.is_none() && self.last_error.is_none()
    }

    pub fn has_stale_data(&self) -> bool {
        self.snapshot.is_some() && self.last_error.is_some()
    }

    pub fn quota(&self) -> Option<&crate::quota::Quota> {
        self.snapshot.as_ref()?.quota.as_ref()
    }

    pub fn version(&self) -> Option<&str> {
        self.snapshot.as_ref()?.version.as_deref()
    }

    pub fn mode(&self) -> Option<&str> {
        self.snapshot.as_ref()?.mode.as_deref()
    }

    pub fn selected_group(&self) -> Option<&ProxyInfo> {
        let snapshot = self.snapshot.as_ref()?;
        snapshot.group(self.selected_group.as_deref()?)
    }

    pub fn selected_group_name(&self) -> Option<&str> {
        self.selected_group.as_deref()
    }

    pub fn select_group(&mut self, name: impl Into<String>) {
        let name = name.into();
        if self
            .snapshot
            .as_ref()
            .is_some_and(|s| s.group(&name).is_some())
        {
            self.selected_group = Some(name);
            self.search.clear();
        }
    }

    pub fn sidebar_sections(&self) -> Vec<SidebarSection<'_>> {
        let Some(snapshot) = self.snapshot.as_ref() else {
            return Vec::new();
        };

        let primary_name = snapshot.primary_group_name();
        let mut primary = None;
        let mut automatic = Vec::new();
        let mut other = Vec::new();

        for group in snapshot.groups() {
            if Some(group.name.as_str()) == primary_name.as_deref() {
                primary = Some(group);
            } else if group
                .group_kind
                .as_ref()
                .is_some_and(GroupKind::is_automatic)
                || group.name.ends_with("-自动")
            {
                automatic.push(group);
            } else {
                other.push(group);
            }
        }

        automatic.sort_by_key(|group| (region_rank(&group.name), group.name.clone()));
        other.sort_by_key(|group| (service_rank(&group.name), group.name.clone()));

        let mut sections = Vec::with_capacity(2);
        let mut core_groups = Vec::new();
        if let Some(primary) = primary {
            core_groups.push(primary);
        }
        core_groups.extend(automatic);

        if !core_groups.is_empty() {
            sections.push(SidebarSection {
                title: "代理组",
                groups: core_groups,
            });
        }
        if !other.is_empty() {
            sections.push(SidebarSection {
                title: "分流规则",
                groups: other,
            });
        }
        sections
    }

    pub fn primary_chain(&self) -> Vec<String> {
        self.snapshot
            .as_ref()
            .map(Snapshot::primary_chain)
            .unwrap_or_default()
    }

    pub fn selected_chain(&self) -> Vec<String> {
        let Some(snapshot) = self.snapshot.as_ref() else {
            return Vec::new();
        };
        let Some(group) = self.selected_group() else {
            return Vec::new();
        };
        snapshot.resolve_chain(&group.name)
    }

    pub fn latency_for(&self, name: &str) -> Option<u32> {
        if self
            .latency_override_at
            .is_some_and(|at| at.elapsed() <= LATENCY_OVERRIDE_TTL)
            && let Some(override_value) = self.latency_overrides.get(name)
        {
            return *override_value;
        }
        self.snapshot
            .as_ref()
            .and_then(|snapshot| snapshot.proxy(name))
            .and_then(|proxy| proxy.latency)
    }

    pub fn node_rows(&self) -> Vec<NodeRow> {
        let Some(snapshot) = self.snapshot.as_ref() else {
            return Vec::new();
        };
        let Some(group) = self.selected_group() else {
            return Vec::new();
        };

        let query = self.search.trim().to_lowercase();
        let pending = self
            .pending_switch
            .as_ref()
            .filter(|pending| pending.group == group.name)
            .map(|pending| pending.node.as_str());

        group
            .members
            .iter()
            .filter_map(|name| snapshot.proxy(name))
            .filter(|proxy| query.is_empty() || proxy.name.to_lowercase().contains(&query))
            .map(|proxy| NodeRow {
                name: proxy.name.clone(),
                kind: proxy.kind.clone(),
                group_kind: proxy.group_kind.clone(),
                latency: self.latency_for(&proxy.name),
                selected: group.now.as_deref() == Some(proxy.name.as_str())
                    || pending == Some(proxy.name.as_str()),
                builtin: is_builtin_node(&proxy.name),
                alive: proxy.alive,
            })
            .collect()
    }

    pub fn node_count(&self) -> usize {
        self.selected_group()
            .map(|group| group.members.len())
            .unwrap_or(0)
    }

    pub fn visible_node_count(&self) -> usize {
        self.node_rows().len()
    }

    pub fn set_testing_group(&mut self, group: Option<String>) {
        self.testing_group = group;
    }

    pub fn apply_latency_results(&mut self, group_name: &str, results: &BTreeMap<String, u32>) {
        let Some(group) = self
            .snapshot
            .as_ref()
            .and_then(|snapshot| snapshot.group(group_name))
        else {
            return;
        };

        // The server returns successful members only; an omitted member may
        // simply not have been probed before the group test deadline. Keep the
        // existing latency for omitted members rather than showing a false
        // timeout.
        let members = group.members.clone();
        for (name, delay) in results {
            if members.contains(name) {
                self.latency_overrides
                    .insert(name.clone(), (*delay > 0).then_some(*delay));
            }
        }
        if !results.is_empty() {
            self.latency_override_at = Some(Instant::now());
        }
    }

    pub fn is_testing_group(&self, group_name: &str) -> bool {
        self.testing_group.as_deref() == Some(group_name)
    }

    pub fn needs_attention_count(&self) -> usize {
        self.node_rows()
            .iter()
            .filter(|row| row.alive == Some(false))
            .count()
    }
}

fn region_rank(name: &str) -> usize {
    const ORDER: &[&str] = &[
        "香港",
        "台湾",
        "日本",
        "新加坡",
        "美国",
        "韩国",
        "澳门",
        "英国",
        "德国",
        "法国",
        "加拿大",
        "澳大利亚",
    ];
    ORDER
        .iter()
        .position(|region| name.contains(region))
        .unwrap_or(50)
}

fn service_rank(name: &str) -> usize {
    match name {
        "国际媒体" => 0,
        "电报代理" => 1,
        "港台番剧" => 2,
        "蒸汽平台" => 3,
        "GLOBAL" => 100,
        _ => 50,
    }
}

/// Format bytes for the status bar. Kept in the core so both the app and tests
/// can use the same rules.
pub fn format_bytes(bytes: u64) -> String {
    const UNITS: &[(&str, f64)] = &[
        ("TB", 1_099_511_627_776.0),
        ("GB", 1_073_741_824.0),
        ("MB", 1_048_576.0),
        ("KB", 1024.0),
    ];
    for (unit, divisor) in UNITS {
        let value = bytes as f64 / divisor;
        // Pick a unit when it rounds to at least 0.995, so 1073741823 B
        // reports 1.0 GB instead of 1024 MB.
        if value >= 0.995 {
            return if value >= 100.0 {
                format!("{value:.0} {unit}")
            } else {
                format!("{value:.1} {unit}")
            };
        }
    }
    format!("{bytes} B")
}

pub fn format_speed(bytes_per_second: u64) -> String {
    if bytes_per_second == 0 {
        return "0 B/s".to_string();
    }
    format!("{}/s", format_bytes(bytes_per_second))
}

/// A short label for how long ago the snapshot was fetched.
pub fn relative_time(age: Duration) -> String {
    let seconds = age.as_secs();
    if seconds < 2 {
        "刚刚".to_string()
    } else if seconds < 60 {
        format!("{seconds} 秒前")
    } else if seconds < 3600 {
        format!("{} 分钟前", seconds / 60)
    } else {
        format!("{} 小时前", seconds / 3600)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::ProxiesResponse;

    fn snapshot() -> Snapshot {
        let raw: ProxiesResponse = serde_json::from_value(serde_json::json!({
            "proxies": {
                "节点选择": {
                    "name": "节点选择", "type": "Selector", "now": "台湾-自动",
                    "all": ["台湾-自动", "🇭🇰|香港-IEPL 01", "🇯🇵|日本-IEPL 01", "DIRECT"]
                },
                "台湾-自动": {
                    "name": "台湾-自动", "type": "URLTest", "now": "🇹🇼|台湾-直连",
                    "all": ["🇹🇼|台湾-直连", "🇹🇼|台湾-IEPL 01"]
                },
                "国际媒体": {
                    "name": "国际媒体", "type": "Selector", "now": "节点选择",
                    "all": ["节点选择", "DIRECT"]
                },
                "GLOBAL": {
                    "name": "GLOBAL", "type": "Selector", "now": "节点选择",
                    "all": ["节点选择", "DIRECT"]
                },
                "香港-自动": {
                    "name": "香港-自动", "type": "URLTest", "now": "🇭🇰|香港-IEPL 01",
                    "all": ["🇭🇰|香港-IEPL 01"]
                },
                "🇭🇰|香港-IEPL 01": {"name": "🇭🇰|香港-IEPL 01", "type": "Trojan",
                    "history": [{"time": "2026-11-29T00:00:00Z", "delay": 120}]},
                "🇯🇵|日本-IEPL 01": {"name": "🇯🇵|日本-IEPL 01", "type": "Trojan"},
                "🇹🇼|台湾-直连": {"name": "🇹🇼|台湾-直连", "type": "Trojan"},
                "🇹🇼|台湾-IEPL 01": {"name": "🇹🇼|台湾-IEPL 01", "type": "Trojan"},
                "DIRECT": {"name": "DIRECT", "type": "Direct"},
                "剩余流量：4.5 GB": {"name": "剩余流量：4.5 GB", "type": "Trojan"},
                "套餐到期：长期有效": {"name": "套餐到期：长期有效", "type": "Trojan"}
            }
        }))
        .unwrap();
        Snapshot::from_api(
            raw,
            Some("v0.30.0".into()),
            Some("rule".into()),
            SystemTime::now(),
        )
    }

    #[test]
    fn selects_primary_group_and_builds_rows() {
        let mut model = Model::default();
        model.apply_snapshot(snapshot());
        assert_eq!(model.selected_group_name(), Some("节点选择"));

        let rows = model.node_rows();
        assert_eq!(rows.len(), 4);
        assert!(
            rows.iter()
                .find(|row| row.name == "台湾-自动")
                .unwrap()
                .is_group()
        );
        assert!(
            rows.iter()
                .find(|row| row.name == "DIRECT")
                .unwrap()
                .builtin
        );
        assert_eq!(
            model.primary_chain(),
            vec!["节点选择", "台湾-自动", "🇹🇼|台湾-直连"]
        );
    }

    #[test]
    fn search_filters_without_changing_selection() {
        let mut model = Model::default();
        model.apply_snapshot(snapshot());
        model.search = "香港".into();
        let rows = model.node_rows();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].name, "🇭🇰|香港-IEPL 01");
        assert_eq!(model.selected_group_name(), Some("节点选择"));
    }

    #[test]
    fn sidebar_sections_prioritize_primary_and_regions() {
        let mut model = Model::default();
        model.apply_snapshot(snapshot());
        let sections = model.sidebar_sections();
        assert_eq!(sections[0].title, "代理组");
        let names: Vec<_> = sections[0]
            .groups
            .iter()
            .map(|group| group.name.as_str())
            .collect();
        assert_eq!(names, vec!["节点选择", "香港-自动", "台湾-自动"]);
        assert_eq!(sections[1].title, "分流规则");
        let services: Vec<_> = sections[1]
            .groups
            .iter()
            .map(|group| group.name.as_str())
            .collect();
        assert_eq!(services.last(), Some(&"GLOBAL"));
    }

    #[test]
    fn selecting_group_clears_search() {
        let mut model = Model::default();
        model.apply_snapshot(snapshot());
        model.search = "香港".into();
        model.select_group("国际媒体");
        assert_eq!(model.selected_group_name(), Some("国际媒体"));
        assert!(model.search.is_empty());
    }

    #[test]
    fn latency_results_override_history_and_zero_means_timeout() {
        let mut model = Model::default();
        model.apply_snapshot(snapshot());
        let mut results = BTreeMap::new();
        results.insert("🇭🇰|香港-IEPL 01".to_string(), 80);
        results.insert("🇯🇵|日本-IEPL 01".to_string(), 0);
        model.apply_latency_results("节点选择", &results);

        assert_eq!(model.latency_for("🇭🇰|香港-IEPL 01"), Some(80));
        assert_eq!(model.latency_for("🇯🇵|日本-IEPL 01"), None);
        assert_eq!(model.latency_for("🇹🇼|台湾-直连"), None);
    }

    #[test]
    fn missing_group_delay_results_keep_existing_latency() {
        let mut model = Model::default();
        model.apply_snapshot(snapshot());
        model
            .snapshot
            .as_mut()
            .unwrap()
            .proxies
            .get_mut("🇯🇵|日本-IEPL 01")
            .unwrap()
            .latency = Some(200);

        let mut results = BTreeMap::new();
        results.insert("🇭🇰|香港-IEPL 01".to_string(), 80);
        model.apply_latency_results("节点选择", &results);

        assert_eq!(model.latency_for("🇭🇰|香港-IEPL 01"), Some(80));
        // Omitted from a partial group-delay response is "not probed", not a
        // failure: keep the previous measurement.
        assert_eq!(model.latency_for("🇯🇵|日本-IEPL 01"), Some(200));
        assert!(
            model
                .snapshot
                .as_ref()
                .unwrap()
                .proxy("台湾-自动")
                .is_some()
        );
    }

    #[test]
    fn traffic_failures_are_not_presented_as_live() {
        let mut model = Model::default();
        let start = Instant::now();
        model.apply_traffic(
            Ok(crate::api::TrafficTotals {
                download: 100,
                upload: 50,
            }),
            start,
        );
        assert!(model.traffic.available);

        model.apply_traffic(Err("offline".into()), start + Duration::from_secs(3));
        assert!(!model.traffic.available);
        assert_eq!(model.traffic.down_speed, 0);
        assert_eq!(model.traffic_error.as_deref(), Some("offline"));

        model.apply_traffic(
            Ok(crate::api::TrafficTotals {
                download: 200,
                upload: 80,
            }),
            start + Duration::from_secs(4),
        );
        assert!(model.traffic.available);
        assert!(model.traffic_error.is_none());
        assert_eq!(model.traffic.down_speed, 0);
    }

    #[test]
    fn traffic_gaps_do_not_become_a_live_spike() {
        let mut traffic = TrafficState::default();
        let start = Instant::now();
        traffic.apply_totals(100, 50, start);
        traffic.apply_totals(1100, 150, start + Duration::from_secs(60));
        assert_eq!(traffic.down_speed, 0);
        assert_eq!(traffic.down_history.len(), 0);
    }

    #[test]
    fn traffic_speed_is_derived_from_totals() {
        let mut traffic = TrafficState::default();
        let start = Instant::now();
        traffic.apply_totals(100, 50, start);
        assert_eq!(traffic.down_speed, 0);
        traffic.apply_totals(1100, 150, start + Duration::from_secs(2));
        assert_eq!(traffic.down_speed, 500);
        assert_eq!(traffic.up_speed, 50);
        assert_eq!(traffic.down_history.back(), Some(&500));
    }

    #[test]
    fn formats_bytes() {
        assert_eq!(format_bytes(0), "0 B");
        assert_eq!(format_bytes(1024), "1.0 KB");
        assert_eq!(format_bytes(5 * 1024 * 1024), "5.0 MB");
        assert_eq!(format_bytes(1_073_741_823), "1.0 GB");
        assert_eq!(format_speed(2048), "2.0 KB/s");
    }
}
