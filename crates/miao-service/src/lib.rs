//! UI-independent service layer for the managed meow core.

pub mod agent;
pub mod authorize;
pub mod config;
pub mod error;
pub mod installer;
pub mod launcher;
pub mod mcp;
pub mod paths;
pub mod proxy;
pub mod rules;
pub mod service;
pub mod settings;
pub mod subscription;
pub mod validate;

pub use agent::{AGENT_CONFIG_FILE, AgentError, AgentGrant, AgentScope, now_unix_ms};
pub use authorize::run_as_admin;
pub use config::{ConfigError, ConfigOptions, RegionRule, build_config};
pub use error::ServiceError;
pub use installer::{
    InstallOutcome, InstallRequest, install, start, stop, uninstall, upgrade, write_install_request,
};
pub use launcher::run_core;
pub use mcp::McpServer;
pub use paths::{
    BundlePaths, MAIN_LABEL, SUBSCRIPTION_LABEL, ServicePaths, user_data_dir,
    user_install_request_path, user_settings_path,
};
pub use proxy::{
    AUDIT_FILE_NAME, AuditEntry, DEFAULT_COOLDOWN, GroupDetail, GroupSummary, ProxyControl,
    ProxyError, ProxyNodeReport, ProxyStatusReport, QuotaReport, RegionSummary, SwitchCommand,
    SwitchOutcome, TestReport, TestedNode, TrafficReport, read_audit_tail,
};
pub use rules::{RuleChange, RuleEntry, RuleMatch, RuleSelector, RulesStore};
pub use service::{
    DEFAULT_API_PORT, InstalledManifest, ServiceController, ServiceState, core_version, is_root,
    probe_api, tun_present,
};
pub use settings::{AppSettings, ConnectionMode};
pub use subscription::{
    DownloadedSubscription, SubscriptionQuota, SubscriptionStatus, download_subscription,
    normalize_subscription_url, parse_subscription_userinfo, read_subscription_url, reconfigure,
    update_subscription, validate_subscription_url, write_options, write_options_file,
};
pub use validate::validate_config;
