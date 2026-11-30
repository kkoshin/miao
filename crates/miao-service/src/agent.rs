//! Opt-in authorization for agent-initiated control.
//!
//! The grant is a per-user JSON file written by the app's “Agent 接入” setting
//! (or `miaoctl agent enable`). The MCP server re-reads it on every tool call,
//! so revoking access takes effect immediately without restarting the agent.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::paths::user_data_dir;

pub const AGENT_CONFIG_FILE: &str = "agent.json";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentScope {
    Read,
    Test,
    Switch,
    Rules,
}

impl AgentScope {
    pub const ALL: [Self; 4] = [Self::Read, Self::Test, Self::Switch, Self::Rules];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Read => "read",
            Self::Test => "test",
            Self::Switch => "switch",
            Self::Rules => "rules",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "read" | "status" | "view" => Some(Self::Read),
            "test" | "delay" => Some(Self::Test),
            "switch" | "write" | "control" => Some(Self::Switch),
            "rules" | "rule" | "direct_rules" | "custom_rules" => Some(Self::Rules),
            _ => None,
        }
    }

    fn grants(self, stored: &str) -> bool {
        Self::parse(stored).is_some_and(|scope| scope == self)
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct AgentGrant {
    pub enabled: bool,
    pub scopes: Vec<String>,
    pub expires_at_unix_ms: Option<u64>,
    pub updated_at_unix_ms: Option<u64>,
}

impl AgentGrant {
    pub fn default_path() -> PathBuf {
        user_data_dir().join(AGENT_CONFIG_FILE)
    }

    /// Missing file means "not enabled"; a malformed file is an error rather
    /// than a silent grant.
    pub fn load(path: &Path) -> Result<Self, AgentError> {
        match fs::read_to_string(path) {
            Ok(text) => serde_json::from_str(&text).map_err(AgentError::Json),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(AgentError::Io(error)),
        }
    }

    pub fn save(&self, path: &Path) -> Result<(), AgentError> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let temporary = path.with_extension("json.tmp");
        fs::write(&temporary, serde_json::to_vec_pretty(self)?)?;
        set_private_permissions(&temporary)?;
        fs::rename(&temporary, path)?;
        Ok(())
    }

    pub fn enable(scopes: Vec<String>, expires_at_unix_ms: Option<u64>) -> Self {
        Self {
            enabled: true,
            scopes,
            expires_at_unix_ms,
            updated_at_unix_ms: Some(now_unix_ms()),
        }
    }

    pub fn disable(&mut self) {
        self.enabled = false;
        self.updated_at_unix_ms = Some(now_unix_ms());
    }

    pub fn is_active_at(&self, now_ms: u64) -> bool {
        self.enabled
            && self
                .expires_at_unix_ms
                .is_none_or(|expires| expires > now_ms)
    }

    pub fn has_scope(&self, scope: AgentScope) -> bool {
        self.scopes.iter().any(|stored| scope.grants(stored))
    }

    pub fn check(&self, scope: AgentScope, now_ms: u64) -> Result<(), AgentError> {
        if !self.enabled {
            return Err(AgentError::Disabled);
        }
        if let Some(expires) = self.expires_at_unix_ms
            && expires <= now_ms
        {
            return Err(AgentError::Expired {
                expires_at_unix_ms: expires,
            });
        }
        if !self.scopes.iter().any(|stored| scope.grants(stored)) {
            return Err(AgentError::ScopeDenied {
                required: scope.as_str().to_string(),
                granted: if self.scopes.is_empty() {
                    "无".to_string()
                } else {
                    self.scopes.join(", ")
                },
            });
        }
        Ok(())
    }

    pub fn remaining_ms(&self, now_ms: u64) -> Option<u64> {
        self.expires_at_unix_ms
            .map(|expires| expires.saturating_sub(now_ms))
    }
}

#[derive(Debug, thiserror::Error)]
pub enum AgentError {
    #[error("Agent 接入未开启")]
    Disabled,
    #[error("Agent 接入已过期")]
    Expired { expires_at_unix_ms: u64 },
    #[error("未授予 {required} 权限（当前：{granted}）")]
    ScopeDenied { required: String, granted: String },
    #[error("读取或写入授权文件失败：{0}")]
    Io(#[from] std::io::Error),
    #[error("授权文件格式错误：{0}")]
    Json(#[from] serde_json::Error),
}

impl AgentError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::Disabled => "agent_disabled",
            Self::Expired { .. } => "agent_expired",
            Self::ScopeDenied { .. } => "scope_denied",
            Self::Io(_) => "agent_io",
            Self::Json(_) => "agent_grant_invalid",
        }
    }
}

pub fn now_unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|age| age.as_millis() as u64)
        .unwrap_or(0)
}

fn set_private_permissions(path: &Path) -> Result<(), AgentError> {
    use std::os::unix::fs::PermissionsExt as _;
    fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_path(label: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "miao-agent-grant-{}-{nanos}-{label}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir.join(AGENT_CONFIG_FILE)
    }

    #[test]
    fn missing_file_is_disabled() {
        let path = temp_path("missing");
        let grant = AgentGrant::load(&path).unwrap();
        assert!(!grant.enabled);
        assert!(matches!(
            grant.check(AgentScope::Read, now_unix_ms()),
            Err(AgentError::Disabled)
        ));
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn save_and_load_round_trips_scopes() {
        let path = temp_path("round-trip");
        let grant = AgentGrant::enable(vec!["read".to_string(), "switch".to_string()], None);
        grant.save(&path).unwrap();
        let loaded = AgentGrant::load(&path).unwrap();
        assert!(loaded.enabled);
        assert_eq!(loaded.scopes, vec!["read", "switch"]);
        let now = now_unix_ms();
        assert!(loaded.check(AgentScope::Read, now).is_ok());
        assert!(loaded.check(AgentScope::Switch, now).is_ok());
        assert!(loaded.has_scope(AgentScope::Read));
        assert!(!loaded.has_scope(AgentScope::Test));
        let error = loaded.check(AgentScope::Test, now).unwrap_err();
        assert_eq!(error.code(), "scope_denied");
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn expiry_is_enforced() {
        let path = temp_path("expiry");
        let grant = AgentGrant::enable(vec!["read".to_string()], Some(1_000));
        grant.save(&path).unwrap();
        let error = AgentGrant::load(&path)
            .unwrap()
            .check(AgentScope::Read, 1_001)
            .unwrap_err();
        assert_eq!(error.code(), "agent_expired");
        assert!(!grant.is_active_at(1_001));
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn disabling_revokes_immediately() {
        let path = temp_path("disable");
        let mut grant = AgentGrant::enable(vec!["read".to_string()], None);
        grant.save(&path).unwrap();
        grant.disable();
        grant.save(&path).unwrap();
        assert!(matches!(
            AgentGrant::load(&path)
                .unwrap()
                .check(AgentScope::Read, now_unix_ms()),
            Err(AgentError::Disabled)
        ));
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn aliases_are_accepted_for_manual_files() {
        let grant = AgentGrant {
            enabled: true,
            scopes: vec!["status".into(), "write".into()],
            ..AgentGrant::default()
        };
        let now = now_unix_ms();
        assert!(grant.check(AgentScope::Read, now).is_ok());
        assert!(grant.check(AgentScope::Switch, now).is_ok());
    }

    #[test]
    fn malformed_file_is_an_error() {
        let path = temp_path("malformed");
        fs::write(&path, "{not json").unwrap();
        let error = AgentGrant::load(&path).unwrap_err();
        assert_eq!(error.code(), "agent_grant_invalid");
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }
}
