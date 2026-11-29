//! Persisted user preferences (connection mode and external API endpoint).

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::error::ServiceError;
use crate::paths::user_settings_path;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ConnectionMode {
    #[default]
    Auto,
    External,
    Managed,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    pub mode: ConnectionMode,
    pub external_api_url: String,
    pub external_secret: Option<String>,
    /// Rules such as `DOMAIN-SUFFIX,example.test,DIRECT` that are prepended to
    /// every generated config. Kept out of code so personal rules stay local.
    pub custom_direct_rules: Vec<String>,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            mode: ConnectionMode::Auto,
            external_api_url: "http://127.0.0.1:9090".to_string(),
            external_secret: None,
            custom_direct_rules: Vec::new(),
        }
    }
}

impl AppSettings {
    /// Missing or corrupt settings should not prevent the window from opening.
    pub fn load() -> Self {
        Self::load_from(&user_settings_path()).unwrap_or_default()
    }

    pub fn load_from(path: &Path) -> Result<Self, ServiceError> {
        match std::fs::read_to_string(path) {
            Ok(text) => Ok(serde_json::from_str(&text)?),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(error.into()),
        }
    }

    pub fn save(&self) -> Result<(), ServiceError> {
        self.save_to(&user_settings_path())
    }

    pub fn save_to(&self, path: &Path) -> Result<(), ServiceError> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(self)?)?;
        set_mode_600(&tmp)?;
        std::fs::rename(&tmp, path)?;
        Ok(())
    }
}

fn set_mode_600(path: &Path) -> Result<(), ServiceError> {
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    Ok(())
}
