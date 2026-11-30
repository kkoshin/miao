//! Agent-facing proxy operations: status, listing, delay tests, switching and
//! an append-only audit trail.
//!
//! Everything here is UI-independent and unprivileged. The desktop UI and the
//! future MCP server use the same policy (`meow_core::selection`) so a manual
//! choice made by a person and one made by an agent follow identical rules.

use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use meow_core::{
    ApiError, Expiry, MeowClient, Snapshot, SwitchError, SwitchTarget, display_name,
    ensure_selector_group, region_code, region_matches, resolve_switch,
};
use serde::{Deserialize, Serialize};

use crate::paths::{ServicePaths, user_data_dir};
use crate::service::{ServiceState, tun_present};
use crate::subscription::SubscriptionStatus;

/// Minimum interval between two *changing* switches from the CLI. Prevents an
/// agent from flapping the exit node while still allowing idempotent retries.
pub const DEFAULT_COOLDOWN: Duration = Duration::from_secs(2);
pub const AUDIT_FILE_NAME: &str = "agent-audit.jsonl";
const AUDIT_ROTATE_BYTES: u64 = 2 * 1024 * 1024;
const VERIFY_ATTEMPTS: u32 = 4;
const VERIFY_INTERVAL: Duration = Duration::from_millis(150);

#[derive(Debug, thiserror::Error)]
pub enum ProxyError {
    #[error(transparent)]
    Api(#[from] ApiError),
    #[error(transparent)]
    Policy(#[from] SwitchError),
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    #[error("用法错误：{0}")]
    Usage(String),
    #[error("切换过于频繁，请在 {retry_after_ms} ms 后重试（--force 可跳过）")]
    Cooldown { retry_after_ms: u64 },
}

impl ProxyError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::Api(ApiError::Transport { .. }) => "api_unreachable",
            Self::Api(ApiError::Status { .. }) => "api_status",
            Self::Api(ApiError::Decode(_)) => "api_decode",
            Self::Api(ApiError::InvalidBaseUrl(_)) => "invalid_api_url",
            Self::Policy(error) => error.code(),
            Self::Io(_) => "io",
            Self::Json(_) => "json",
            Self::Usage(_) => "usage",
            Self::Cooldown { .. } => "cooldown",
        }
    }

    /// Process exit code used by `meowctl proxy`: 2 for usage/policy,
    /// 3 for an unreachable or unhealthy API, 1 for local failures.
    pub fn exit_code(&self) -> i32 {
        match self {
            Self::Api(ApiError::InvalidBaseUrl(_)) | Self::Policy(_) | Self::Usage(_) => 2,
            Self::Cooldown { .. } => 2,
            Self::Api(_) => 3,
            Self::Io(_) | Self::Json(_) => 1,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct ProxyStatusReport {
    pub api_url: String,
    pub service: ServiceState,
    pub version: Option<String>,
    pub mode: Option<String>,
    pub primary_group: Option<String>,
    pub chain: Vec<String>,
    pub latency_ms: Option<u32>,
    pub groups: usize,
    pub nodes: usize,
    pub quota: Option<QuotaReport>,
    pub traffic: Option<TrafficReport>,
    pub tun: bool,
    pub last_update: Option<SubscriptionStatus>,
    pub fetched_at_unix: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct QuotaReport {
    pub remaining: Option<String>,
    pub expiry: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct TrafficReport {
    pub download_bytes: u64,
    pub upload_bytes: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct GroupSummary {
    pub name: String,
    pub kind: String,
    pub selector: bool,
    pub current: Option<String>,
    pub members: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct GroupDetail {
    pub group: GroupSummary,
    pub regions: Vec<RegionSummary>,
    pub nodes: Vec<ProxyNodeReport>,
}

#[derive(Debug, Clone, Serialize)]
pub struct RegionSummary {
    pub region: String,
    pub count: usize,
    pub best_latency_ms: Option<u32>,
    pub current: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ProxyNodeReport {
    pub name: String,
    /// Name without a leading flag emoji.
    pub display_name: String,
    pub kind: String,
    pub region: Option<String>,
    pub latency_ms: Option<u32>,
    pub alive: Option<bool>,
    pub selected: bool,
    pub is_group: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct TestReport {
    pub group: String,
    /// Members that were eligible for testing.
    pub tested: usize,
    /// Members with a successful, non-zero delay.
    pub succeeded: usize,
    pub results: Vec<TestedNode>,
}

#[derive(Debug, Clone, Serialize)]
pub struct TestedNode {
    pub name: String,
    pub display_name: String,
    pub region: Option<String>,
    pub latency_ms: u32,
    pub selected: bool,
}

#[derive(Debug, Clone)]
pub struct SwitchCommand {
    pub group: Option<String>,
    pub target: SwitchTarget,
    pub dry_run: bool,
    pub force: bool,
    /// Run a fresh group delay test before resolving `--fastest`.
    pub test: bool,
    pub test_timeout_ms: u32,
}

#[derive(Debug, Clone, Serialize)]
pub struct SwitchOutcome {
    pub changed: bool,
    pub dry_run: bool,
    pub group: String,
    pub node: String,
    pub chain: Vec<String>,
    pub latency_ms: Option<u32>,
    /// `None` for a dry run; `false` means the core accepted the request but
    /// the next snapshot did not confirm it yet.
    pub verified: Option<bool>,
    pub warning: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditEntry {
    pub at_unix_ms: u64,
    pub actor: String,
    pub pid: u32,
    pub action: String,
    pub group: Option<String>,
    pub node: Option<String>,
    pub dry_run: bool,
    pub changed: Option<bool>,
    pub verified: Option<bool>,
    pub chain: Vec<String>,
    /// `ok`, `unchanged`, `dry_run` or `error`.
    pub result: String,
    pub summary: Option<String>,
    pub error: Option<String>,
}

pub struct ProxyControl {
    client: MeowClient,
    paths: ServicePaths,
    audit_path: PathBuf,
    actor: String,
    cooldown: Duration,
}

impl ProxyControl {
    pub fn new(client: MeowClient, paths: ServicePaths, audit_path: impl Into<PathBuf>) -> Self {
        Self {
            client,
            paths,
            audit_path: audit_path.into(),
            actor: current_actor(),
            cooldown: DEFAULT_COOLDOWN,
        }
    }

    /// Default location: the per-user support directory next to settings.json.
    pub fn user_default(client: MeowClient, paths: ServicePaths) -> Self {
        let audit_path = user_data_dir().join(AUDIT_FILE_NAME);
        Self::new(client, paths, audit_path)
    }

    pub fn with_cooldown(mut self, cooldown: Duration) -> Self {
        self.cooldown = cooldown;
        self
    }

    /// Name recorded in the audit log, e.g. an MCP client's `clientInfo.name`.
    pub fn with_actor(mut self, actor: impl Into<String>) -> Self {
        self.actor = actor.into();
        self
    }

    pub fn set_actor(&mut self, actor: impl Into<String>) {
        self.actor = actor.into();
    }

    /// Record a non-proxy control action (for example a custom-rule edit) in
    /// the same audit trail as switches and delay tests.
    pub fn record_agent_action(
        &self,
        action: &str,
        summary: impl Into<String>,
        result: &str,
        error: Option<String>,
    ) {
        let _ = self.append_audit(AuditEntry {
            at_unix_ms: unix_ms(),
            actor: self.actor.clone(),
            pid: std::process::id(),
            action: action.to_string(),
            group: None,
            node: None,
            dry_run: false,
            changed: None,
            verified: None,
            chain: Vec::new(),
            result: result.to_string(),
            summary: Some(summary.into()),
            error,
        });
    }

    pub fn audit_path(&self) -> &Path {
        &self.audit_path
    }

    pub fn api_url(&self) -> &str {
        self.client.base_url()
    }

    pub fn status(&self, service: ServiceState) -> Result<ProxyStatusReport, ProxyError> {
        let snapshot = self.client.fetch_snapshot()?;
        let chain = snapshot.primary_chain();
        let quota = snapshot.quota.as_ref().map(|quota| QuotaReport {
            remaining: quota
                .remaining
                .as_ref()
                .map(ToString::to_string)
                .or_else(|| quota.remaining_raw.clone()),
            expiry: match quota.expiry.as_ref() {
                Some(Expiry::LongTerm) => Some("长期有效".to_string()),
                Some(Expiry::Date(date)) => Some(date.normalized.clone()),
                Some(Expiry::Other(value)) => Some(value.clone()),
                None => quota.expiry_raw.clone(),
            },
        });
        let traffic = self
            .client
            .connections_totals()
            .ok()
            .map(|totals| TrafficReport {
                download_bytes: totals.download,
                upload_bytes: totals.upload,
            });

        Ok(ProxyStatusReport {
            api_url: self.client.base_url().to_string(),
            service,
            version: snapshot.version.clone(),
            mode: snapshot.mode.clone(),
            primary_group: snapshot.primary_group_name(),
            latency_ms: snapshot.leaf_latency(&chain),
            groups: snapshot.groups().count(),
            nodes: snapshot
                .proxies
                .values()
                .filter(|proxy| !proxy.is_group())
                .count(),
            chain,
            quota,
            traffic,
            tun: tun_present(),
            last_update: SubscriptionStatus::read(&self.paths.last_update_path()),
            fetched_at_unix: snapshot
                .fetched_at
                .duration_since(UNIX_EPOCH)
                .map(|age| age.as_secs())
                .unwrap_or(0),
        })
    }

    pub fn group_summaries(&self) -> Result<Vec<GroupSummary>, ProxyError> {
        let snapshot = self.client.fetch_snapshot()?;
        let primary = snapshot.primary_group_name();
        let mut groups: Vec<GroupSummary> = snapshot.groups().map(summarize).collect();
        groups.sort_by_key(|group| {
            (
                Some(group.name.as_str()) != primary.as_deref(),
                group.name.clone(),
            )
        });
        Ok(groups)
    }

    pub fn group_detail(
        &self,
        group: Option<&str>,
        region: Option<&str>,
        full: bool,
    ) -> Result<GroupDetail, ProxyError> {
        let snapshot = self.client.fetch_snapshot()?;
        let group_name = resolve_group_name(&snapshot, group)?;
        let info = snapshot
            .group(&group_name)
            .ok_or_else(|| SwitchError::GroupNotFound(group_name.clone()))?;

        let members: Vec<&String> = info
            .members
            .iter()
            .filter(|member| !meow_core::is_info_node(member))
            .filter(|member| region.is_none_or(|query| region_matches(member, query)))
            .collect();
        if members.is_empty()
            && let Some(query) = region
        {
            return Err(SwitchError::NoMatch {
                group: group_name,
                query: query.to_string(),
            }
            .into());
        }

        let nodes = if full {
            members
                .iter()
                .map(|name| node_report(&snapshot, info, name))
                .collect()
        } else {
            Vec::new()
        };
        let regions = if full {
            Vec::new()
        } else {
            summarize_regions(&snapshot, info, &members)
        };

        Ok(GroupDetail {
            group: summarize(info),
            regions,
            nodes,
        })
    }

    pub fn test_group(
        &self,
        group: Option<&str>,
        timeout_ms: u32,
    ) -> Result<TestReport, ProxyError> {
        if timeout_ms == 0 {
            return Err(ProxyError::Usage("--timeout 必须大于 0".to_string()));
        }

        let snapshot = self.client.fetch_snapshot()?;
        let group_name = resolve_group_name(&snapshot, group)?;
        ensure_selector_group(&snapshot, &group_name)?;
        let info = snapshot
            .group(&group_name)
            .ok_or_else(|| SwitchError::GroupNotFound(group_name.clone()))?;

        let results = self
            .client
            .group_delay_with_timeout(&group_name, timeout_ms)?;
        let members: Vec<&str> = info.members.iter().map(String::as_str).collect();
        let mut tested: Vec<TestedNode> = results
            .iter()
            .filter(|(name, delay)| members.contains(&name.as_str()) && **delay > 0)
            .map(|(name, delay)| TestedNode {
                name: name.clone(),
                display_name: display_name(name),
                region: region_code(name).map(str::to_string),
                latency_ms: *delay,
                selected: info.now.as_deref() == Some(name.as_str()),
            })
            .collect();
        tested.sort_by_key(|node| node.latency_ms);

        let report = TestReport {
            group: group_name.clone(),
            tested: members.len(),
            succeeded: tested.len(),
            results: tested,
        };
        let _ = self.append_audit(AuditEntry {
            at_unix_ms: unix_ms(),
            actor: self.actor.clone(),
            pid: std::process::id(),
            action: "test".to_string(),
            group: Some(group_name),
            node: None,
            dry_run: false,
            changed: None,
            verified: None,
            chain: Vec::new(),
            result: "ok".to_string(),
            summary: Some(format!("{}/{} 成功", report.succeeded, report.tested)),
            error: None,
        });
        Ok(report)
    }

    pub fn switch(&self, command: &SwitchCommand) -> Result<SwitchOutcome, ProxyError> {
        let mut trace = SwitchTrace::default();
        let result = self.switch_inner(command, &mut trace);

        let entry = AuditEntry {
            at_unix_ms: unix_ms(),
            actor: self.actor.clone(),
            pid: std::process::id(),
            action: "switch".to_string(),
            group: trace.group.clone(),
            node: trace.node.clone(),
            dry_run: command.dry_run,
            changed: trace.changed,
            verified: trace.verified,
            chain: trace.chain.clone(),
            result: match &result {
                Ok(outcome) if outcome.dry_run => "dry_run".to_string(),
                Ok(outcome) if outcome.changed => "ok".to_string(),
                Ok(_) => "unchanged".to_string(),
                Err(_) => "error".to_string(),
            },
            summary: command.test.then(|| "切换前已测速".to_string()),
            error: result.as_ref().err().map(ToString::to_string),
        };
        // Auditing must never turn a successful switch into a failed one.
        let _ = self.append_audit(entry);

        result
    }

    fn switch_inner(
        &self,
        command: &SwitchCommand,
        trace: &mut SwitchTrace,
    ) -> Result<SwitchOutcome, ProxyError> {
        if command.test
            && !matches!(
                command.target,
                SwitchTarget::Fastest | SwitchTarget::FastestInRegion(_)
            )
        {
            return Err(ProxyError::Usage(
                "--test 只能和 --fastest 一起使用".to_string(),
            ));
        }
        if command.test_timeout_ms == 0 {
            return Err(ProxyError::Usage("--timeout 必须大于 0".to_string()));
        }

        let snapshot = self.client.fetch_snapshot()?;
        let group_name = resolve_group_name(&snapshot, command.group.as_deref())?;
        trace.group = Some(group_name.clone());
        ensure_selector_group(&snapshot, &group_name)?;

        let latencies = if command.test {
            Some(
                self.client
                    .group_delay_with_timeout(&group_name, command.test_timeout_ms)?,
            )
        } else {
            None
        };
        let selection = resolve_switch(
            &snapshot,
            Some(&group_name),
            &command.target,
            latencies.as_ref(),
        )?;
        trace.node = Some(selection.node.clone());
        let node = selection.node;

        let current = snapshot
            .group(&group_name)
            .and_then(|group| group.now.as_deref());
        let changed = current != Some(node.as_str());
        trace.changed = Some(changed);

        if !changed {
            let chain = snapshot.resolve_chain(&group_name);
            trace.chain = chain.clone();
            trace.verified = Some(true);
            return Ok(SwitchOutcome {
                changed: false,
                dry_run: command.dry_run,
                latency_ms: snapshot.leaf_latency(&chain),
                group: group_name,
                node,
                chain,
                verified: Some(true),
                warning: None,
            });
        }

        if command.dry_run {
            let projected = project_selection(&snapshot, &group_name, &node);
            let chain = projected.resolve_chain(&group_name);
            trace.chain = chain.clone();
            return Ok(SwitchOutcome {
                changed: true,
                dry_run: true,
                latency_ms: projected.leaf_latency(&chain),
                group: group_name,
                node,
                chain,
                verified: None,
                warning: None,
            });
        }

        if !command.force
            && let Some(last_change_ms) = last_change_ms(&self.audit_path)
        {
            let elapsed = unix_ms().saturating_sub(last_change_ms);
            let cooldown_ms = self.cooldown.as_millis() as u64;
            if elapsed < cooldown_ms {
                return Err(ProxyError::Cooldown {
                    retry_after_ms: cooldown_ms - elapsed,
                });
            }
        }

        self.client.switch_proxy(&group_name, &node)?;

        let (mut latest, verified) = self.verify_selection(snapshot, &group_name, &node);
        if !verified {
            latest = project_selection(&latest, &group_name, &node);
        }
        let chain = latest.resolve_chain(&group_name);
        trace.chain = chain.clone();
        trace.verified = Some(verified);

        Ok(SwitchOutcome {
            changed: true,
            dry_run: false,
            latency_ms: latest.leaf_latency(&chain),
            group: group_name,
            node,
            chain,
            verified: Some(verified),
            warning: (!verified).then(|| "切换请求已提交，但快照尚未确认新选择".to_string()),
        })
    }

    fn verify_selection(&self, original: Snapshot, group: &str, node: &str) -> (Snapshot, bool) {
        let mut latest = original;
        for attempt in 0..VERIFY_ATTEMPTS {
            if attempt > 0 {
                std::thread::sleep(VERIFY_INTERVAL);
            }
            match self.client.fetch_snapshot() {
                Ok(fresh) => {
                    let confirmed = fresh
                        .group(group)
                        .and_then(|group| group.now.as_deref())
                        .is_some_and(|current| current == node);
                    latest = fresh;
                    if confirmed {
                        return (latest, true);
                    }
                }
                // The PUT already succeeded; a transient read failure only
                // means verification is inconclusive.
                Err(_) => continue,
            }
        }
        (latest, false)
    }

    fn append_audit(&self, entry: AuditEntry) -> io::Result<()> {
        if let Some(parent) = self.audit_path.parent() {
            fs::create_dir_all(parent)?;
        }
        rotate_audit_if_needed(&self.audit_path)?;
        let mut line = serde_json::to_string(&entry).map_err(io::Error::other)?;
        line.push('\n');

        let mut file = {
            use std::os::unix::fs::OpenOptionsExt as _;
            OpenOptions::new()
                .create(true)
                .append(true)
                .mode(0o600)
                .open(&self.audit_path)?
        };
        file.write_all(line.as_bytes())
    }
}

#[derive(Debug, Default)]
struct SwitchTrace {
    group: Option<String>,
    node: Option<String>,
    chain: Vec<String>,
    changed: Option<bool>,
    verified: Option<bool>,
}

fn resolve_group_name(snapshot: &Snapshot, group: Option<&str>) -> Result<String, SwitchError> {
    group
        .map(str::trim)
        .filter(|group| !group.is_empty())
        .map(str::to_string)
        .or_else(|| snapshot.primary_group_name())
        .ok_or_else(|| SwitchError::GroupNotFound("当前没有可用的代理组".to_string()))
}

fn summarize(group: &meow_core::ProxyInfo) -> GroupSummary {
    GroupSummary {
        name: group.name.clone(),
        kind: group.kind.clone(),
        selector: group.is_selector(),
        current: group.now.clone(),
        members: group.members.len(),
    }
}

fn node_report(snapshot: &Snapshot, group: &meow_core::ProxyInfo, name: &str) -> ProxyNodeReport {
    let proxy = snapshot.proxy(name);
    ProxyNodeReport {
        name: name.to_string(),
        display_name: display_name(name),
        kind: proxy.map(|proxy| proxy.kind.clone()).unwrap_or_default(),
        region: region_code(name).map(str::to_string),
        latency_ms: proxy.and_then(|proxy| proxy.latency),
        alive: proxy.and_then(|proxy| proxy.alive),
        selected: group.now.as_deref() == Some(name),
        is_group: proxy.is_some_and(|proxy| proxy.is_group()),
    }
}

fn summarize_regions(
    snapshot: &Snapshot,
    group: &meow_core::ProxyInfo,
    members: &[&String],
) -> Vec<RegionSummary> {
    let mut regions: BTreeMap<String, RegionSummary> = BTreeMap::new();
    for name in members {
        let region = region_code(name)
            .map(str::to_string)
            .unwrap_or_else(|| "其他".to_string());
        let entry = regions.entry(region.clone()).or_insert(RegionSummary {
            region,
            count: 0,
            best_latency_ms: None,
            current: None,
        });
        entry.count += 1;
        if let Some(latency) = snapshot.proxy(name).and_then(|proxy| proxy.latency) {
            entry.best_latency_ms = Some(
                entry
                    .best_latency_ms
                    .map_or(latency, |best| best.min(latency)),
            );
        }
        if group.now.as_deref() == Some(name.as_str()) {
            entry.current = Some((*name).clone());
        }
    }

    let mut regions: Vec<RegionSummary> = regions.into_values().collect();
    regions.sort_by(|left, right| {
        left.best_latency_ms
            .unwrap_or(u32::MAX)
            .cmp(&right.best_latency_ms.unwrap_or(u32::MAX))
            .then_with(|| left.region.cmp(&right.region))
    });
    regions
}

fn project_selection(snapshot: &Snapshot, group: &str, node: &str) -> Snapshot {
    let mut projected = snapshot.clone();
    if let Some(info) = projected.proxies.get_mut(group) {
        info.now = Some(node.to_string());
    }
    projected
}

fn unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|age| age.as_millis() as u64)
        .unwrap_or(0)
}

fn current_actor() -> String {
    std::env::var("MEOW_AGENT")
        .ok()
        .filter(|value| !value.trim().is_empty())
        .or_else(|| {
            std::env::var("USER")
                .ok()
                .filter(|value| !value.trim().is_empty())
        })
        .unwrap_or_else(|| "meowctl".to_string())
}

fn rotate_audit_if_needed(path: &Path) -> io::Result<()> {
    let Ok(metadata) = fs::metadata(path) else {
        return Ok(());
    };
    if metadata.len() <= AUDIT_ROTATE_BYTES {
        return Ok(());
    }
    let rotated = path.with_extension("jsonl.1");
    let _ = fs::remove_file(&rotated);
    fs::rename(path, rotated)
}

/// Read the last `limit` audit entries, oldest first. Malformed lines are
/// ignored so a partially written line never breaks the listing.
pub fn read_audit_tail(path: &Path, limit: usize) -> Vec<AuditEntry> {
    let Ok(text) = fs::read_to_string(path) else {
        return Vec::new();
    };
    let mut entries: Vec<AuditEntry> = text
        .lines()
        .rev()
        .take(limit)
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect();
    entries.reverse();
    entries
}

fn last_change_ms(path: &Path) -> Option<u64> {
    read_audit_tail(path, 200)
        .into_iter()
        .rev()
        .find(|entry| {
            entry.action == "switch" && entry.result == "ok" && entry.changed == Some(true)
        })
        .map(|entry| entry.at_unix_ms)
}
