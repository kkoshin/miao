//! Custom DIRECT rules, managed by agents through MCP.
//!
//! The old settings panel asked people to type raw Clash rules. This module
//! accepts a domain or CIDR plus a match kind, builds the rule, validates it,
//! and optionally rebuilds the config through the same root helper the app
//! used.

use std::net::IpAddr;
use std::path::PathBuf;

use serde::Serialize;

use crate::authorize::run_as_admin;
use crate::config::ConfigOptions;
use crate::error::ServiceError;
use crate::paths::{ServicePaths, user_settings_path};
use crate::service::{DEFAULT_API_PORT, ServiceController};
use crate::settings::AppSettings;
use crate::subscription::write_options_file;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuleMatch {
    /// `DOMAIN-SUFFIX`: the domain and all subdomains.
    Suffix,
    /// `DOMAIN`: only this exact host.
    Exact,
    /// `DOMAIN-KEYWORD`: any host containing the text.
    Keyword,
    /// `IP-CIDR` / `IP-CIDR6`: an address range.
    Cidr,
}

impl RuleMatch {
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "suffix" | "domain-suffix" | "subdomain" => Some(Self::Suffix),
            "exact" | "domain" | "host" => Some(Self::Exact),
            "keyword" | "contains" => Some(Self::Keyword),
            "cidr" | "ip" | "ip-cidr" | "network" => Some(Self::Cidr),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Suffix => "suffix",
            Self::Exact => "exact",
            Self::Keyword => "keyword",
            Self::Cidr => "cidr",
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct RuleEntry {
    /// 1-based position in the saved list.
    pub index: usize,
    pub rule: String,
    pub description: String,
}

#[derive(Debug, Clone)]
pub enum RuleSelector {
    Index(usize),
    Target(String),
}

#[derive(Debug, Clone)]
pub struct RuleChange {
    pub changed: bool,
    pub duplicate: bool,
    pub rule: String,
    pub description: String,
    pub rules: Vec<RuleEntry>,
}

#[derive(Debug, Clone)]
pub struct RulesStore {
    paths: ServicePaths,
    settings_path: PathBuf,
}

impl RulesStore {
    pub fn new(paths: ServicePaths, settings_path: impl Into<PathBuf>) -> Self {
        Self {
            paths,
            settings_path: settings_path.into(),
        }
    }

    pub fn user_default(paths: ServicePaths) -> Self {
        Self::new(paths, user_settings_path())
    }

    pub fn settings_path(&self) -> &std::path::Path {
        &self.settings_path
    }

    pub fn list(&self) -> Result<Vec<RuleEntry>, ServiceError> {
        Ok(entries(&self.load()?.custom_direct_rules))
    }

    pub fn add(&self, target: &str, kind: RuleMatch) -> Result<RuleChange, ServiceError> {
        let rule = build_rule(target, kind)?;
        let description = describe_rule(&rule);
        let mut settings = self.load()?;
        if settings
            .custom_direct_rules
            .iter()
            .any(|existing| existing.eq_ignore_ascii_case(&rule))
        {
            return Ok(RuleChange {
                changed: false,
                duplicate: true,
                rule,
                description,
                rules: entries(&settings.custom_direct_rules),
            });
        }

        settings.custom_direct_rules.push(rule.clone());
        self.save(&settings)?;
        Ok(RuleChange {
            changed: true,
            duplicate: false,
            rule,
            description,
            rules: entries(&settings.custom_direct_rules),
        })
    }

    pub fn remove(&self, selector: &RuleSelector) -> Result<RuleChange, ServiceError> {
        let mut settings = self.load()?;
        let position = match selector {
            RuleSelector::Index(index) => {
                if *index == 0 || *index > settings.custom_direct_rules.len() {
                    return Err(ServiceError::Validation(format!(
                        "规则序号 {index} 超出范围（1..={}）",
                        settings.custom_direct_rules.len()
                    )));
                }
                *index - 1
            }
            RuleSelector::Target(target) => {
                let target = normalize_target(target)?;
                let matches: Vec<usize> = settings
                    .custom_direct_rules
                    .iter()
                    .enumerate()
                    .filter(|(_, rule)| rule_target(rule).eq_ignore_ascii_case(&target))
                    .map(|(index, _)| index)
                    .collect();
                match matches.as_slice() {
                    [] => {
                        return Err(ServiceError::Validation(format!(
                            "没有找到目标为 {target} 的规则；先用 rules_list 查看当前规则"
                        )));
                    }
                    [index] => *index,
                    _ => {
                        return Err(ServiceError::Validation(format!(
                            "目标 {target} 对应多条规则（序号 {}）；请按 index 删除",
                            matches
                                .iter()
                                .map(|index| (index + 1).to_string())
                                .collect::<Vec<_>>()
                                .join(", ")
                        )));
                    }
                }
            }
        };

        let rule = settings.custom_direct_rules.remove(position);
        self.save(&settings)?;
        Ok(RuleChange {
            changed: true,
            duplicate: false,
            description: describe_rule(&rule),
            rule,
            rules: entries(&settings.custom_direct_rules),
        })
    }

    /// Rebuild the config with the saved rules and hot-reload it.
    ///
    /// This is the same privileged path the settings panel used: a temporary
    /// options file is written, `miaoctl reconfigure` runs through the macOS
    /// administrator prompt, and the file is removed afterwards.
    pub fn apply(&self, secret: Option<&str>) -> Result<(), ServiceError> {
        let settings = self.load()?;
        let controller = ServiceController::new(self.paths.clone(), None);
        if !controller.managed_installed() {
            return Err(ServiceError::Other(
                "内置内核尚未安装，无法应用规则".to_string(),
            ));
        }

        let miaoctl = self.paths.miaoctl_path();
        if !miaoctl.is_file() {
            return Err(ServiceError::Other(format!(
                "找不到 miaoctl：{}",
                miaoctl.display()
            )));
        }

        let manifest = controller.manifest();
        let options = ConfigOptions {
            mixed_port: manifest
                .as_ref()
                .map(|manifest| manifest.mixed_port)
                .unwrap_or(7890),
            api_port: manifest
                .as_ref()
                .map(|manifest| manifest.api_port)
                .unwrap_or(DEFAULT_API_PORT),
            direct_rules: settings.custom_direct_rules.clone(),
            allow_missing_groups: true,
            ..ConfigOptions::default()
        };
        let options_path = write_options_file(&options)?;
        let mut args = vec![
            "reconfigure".to_string(),
            "--options".to_string(),
            options_path.to_string_lossy().to_string(),
            "--run-dir".to_string(),
            self.paths.root.to_string_lossy().to_string(),
            "--core".to_string(),
            self.paths.core_path().to_string_lossy().to_string(),
            "--api".to_string(),
            controller.managed_api_url(),
        ];
        if let Some(secret) = secret.filter(|secret| !secret.is_empty()) {
            args.push("--secret".to_string());
            args.push(secret.to_string());
        }

        let result = run_as_admin(&miaoctl, &args);
        let _ = std::fs::remove_file(&options_path);
        result.map(|_| ())
    }

    fn load(&self) -> Result<AppSettings, ServiceError> {
        AppSettings::load_from(&self.settings_path)
    }

    fn save(&self, settings: &AppSettings) -> Result<(), ServiceError> {
        settings.save_to(&self.settings_path)
    }
}

fn build_rule(target: &str, kind: RuleMatch) -> Result<String, ServiceError> {
    let target = target.trim();
    if target.is_empty() {
        return Err(ServiceError::Validation("目标不能为空".to_string()));
    }
    if target
        .chars()
        .any(|c| c.is_control() || c == ',' || c.is_whitespace())
    {
        return Err(ServiceError::Validation(
            "目标不能包含逗号、空格或控制字符".to_string(),
        ));
    }

    match kind {
        RuleMatch::Cidr => build_cidr_rule(target),
        RuleMatch::Suffix | RuleMatch::Exact | RuleMatch::Keyword => {
            build_domain_rule(target, kind)
        }
    }
}

fn build_domain_rule(target: &str, kind: RuleMatch) -> Result<String, ServiceError> {
    let wildcard = target.starts_with("*.");
    if wildcard && kind == RuleMatch::Exact {
        return Err(ServiceError::Validation(
            "exact 不支持通配符；请使用 suffix".to_string(),
        ));
    }

    let mut value = target.trim_end_matches('.').to_ascii_lowercase();
    if kind == RuleMatch::Suffix {
        value = value
            .trim_start_matches("*.")
            .trim_start_matches('.')
            .to_string();
    } else if value.starts_with('.') {
        return Err(ServiceError::Validation("域名不能以点开头".to_string()));
    }

    if value.is_empty() || value.len() > 253 {
        return Err(ServiceError::Validation(
            "域名长度必须在 1..=253 之间".to_string(),
        ));
    }
    if !value
        .chars()
        .all(|c| c.is_alphanumeric() || matches!(c, '-' | '.' | '_'))
    {
        return Err(ServiceError::Validation(
            "域名只能包含字母、数字、连字符、点和下划线".to_string(),
        ));
    }

    let rule_type = match kind {
        RuleMatch::Suffix => "DOMAIN-SUFFIX",
        RuleMatch::Exact => "DOMAIN",
        RuleMatch::Keyword => "DOMAIN-KEYWORD",
        RuleMatch::Cidr => unreachable!(),
    };
    Ok(format!("{rule_type},{value},DIRECT"))
}

fn build_cidr_rule(target: &str) -> Result<String, ServiceError> {
    let (address, prefix) = match target.split_once('/') {
        Some((address, prefix)) => (address.trim(), Some(prefix.trim())),
        None => (target, None),
    };
    let address: IpAddr = address
        .parse()
        .map_err(|_| ServiceError::Validation(format!("无法解析 IP 地址或 CIDR：{target}")))?;
    let max_prefix = if address.is_ipv4() { 32 } else { 128 };
    let prefix = match prefix {
        Some(prefix) => prefix
            .parse::<u8>()
            .map_err(|_| ServiceError::Validation(format!("无法解析前缀长度：{prefix}")))?,
        // A bare IP means a single host, which is friendlier than asking the
        // agent to spell /32 or /128.
        None => max_prefix,
    };
    if prefix > max_prefix {
        return Err(ServiceError::Validation(format!(
            "{address} 的前缀长度必须在 0..={max_prefix} 之间"
        )));
    }

    let rule_type = if address.is_ipv4() {
        "IP-CIDR"
    } else {
        "IP-CIDR6"
    };
    Ok(format!("{rule_type},{address}/{prefix},DIRECT,no-resolve"))
}

fn normalize_target(target: &str) -> Result<String, ServiceError> {
    let target = target.trim();
    if target.is_empty() {
        return Err(ServiceError::Validation("目标不能为空".to_string()));
    }
    Ok(target
        .trim_start_matches("*.")
        .trim_start_matches('.')
        .trim_end_matches('.')
        .to_ascii_lowercase())
}

fn rule_target(rule: &str) -> &str {
    rule.split(',').nth(1).unwrap_or(rule).trim()
}

fn entries(rules: &[String]) -> Vec<RuleEntry> {
    rules
        .iter()
        .enumerate()
        .map(|(index, rule)| RuleEntry {
            index: index + 1,
            rule: rule.clone(),
            description: describe_rule(rule),
        })
        .collect()
}

fn describe_rule(rule: &str) -> String {
    let mut fields = rule.split(',');
    let rule_type = fields
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_uppercase();
    let value = fields.next().unwrap_or_default().trim();
    match rule_type.as_str() {
        "DOMAIN-SUFFIX" => format!("{value} 及其子域名直连"),
        "DOMAIN" => format!("只有 {value} 直连"),
        "DOMAIN-KEYWORD" => format!("域名包含 {value} 时直连"),
        "IP-CIDR" | "IP-CIDR6" => format!("{value} 网段直连"),
        _ => "自定义规则".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_domain_rules() {
        assert_eq!(
            build_rule("Example.COM", RuleMatch::Suffix).unwrap(),
            "DOMAIN-SUFFIX,example.com,DIRECT"
        );
        assert_eq!(
            build_rule("*.example.com", RuleMatch::Suffix).unwrap(),
            "DOMAIN-SUFFIX,example.com,DIRECT"
        );
        assert_eq!(
            build_rule("example.com", RuleMatch::Exact).unwrap(),
            "DOMAIN,example.com,DIRECT"
        );
        assert_eq!(
            build_rule("example", RuleMatch::Keyword).unwrap(),
            "DOMAIN-KEYWORD,example,DIRECT"
        );
    }

    #[test]
    fn builds_cidr_rules() {
        assert_eq!(
            build_rule("10.0.0.0/8", RuleMatch::Cidr).unwrap(),
            "IP-CIDR,10.0.0.0/8,DIRECT,no-resolve"
        );
        assert_eq!(
            build_rule("2001:db8::/32", RuleMatch::Cidr).unwrap(),
            "IP-CIDR6,2001:db8::/32,DIRECT,no-resolve"
        );
        assert_eq!(
            build_rule("1.2.3.4", RuleMatch::Cidr).unwrap(),
            "IP-CIDR,1.2.3.4/32,DIRECT,no-resolve"
        );
    }

    #[test]
    fn rejects_invalid_targets() {
        assert!(build_rule("", RuleMatch::Suffix).is_err());
        assert!(build_rule("a,b", RuleMatch::Suffix).is_err());
        assert!(build_rule("*.example.com", RuleMatch::Exact).is_err());
        assert!(build_rule("not-an-ip", RuleMatch::Cidr).is_err());
        assert!(build_rule("10.0.0.0/33", RuleMatch::Cidr).is_err());
        assert!(build_rule("example.*.com", RuleMatch::Suffix).is_err());
    }

    #[test]
    fn describes_rules_for_agents() {
        assert_eq!(
            describe_rule("DOMAIN-SUFFIX,example.com,DIRECT"),
            "example.com 及其子域名直连"
        );
        assert_eq!(
            describe_rule("IP-CIDR,10.0.0.0/8,DIRECT,no-resolve"),
            "10.0.0.0/8 网段直连"
        );
    }

    #[test]
    fn match_aliases_are_accepted() {
        assert_eq!(RuleMatch::parse("domain-suffix"), Some(RuleMatch::Suffix));
        assert_eq!(RuleMatch::parse("host"), Some(RuleMatch::Exact));
        assert_eq!(RuleMatch::parse("network"), Some(RuleMatch::Cidr));
        assert_eq!(RuleMatch::parse("unknown"), None);
    }
}
