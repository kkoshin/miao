//! Persisted user preferences.

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::error::ServiceError;
use crate::paths::user_settings_path;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ConnectionMode {
    #[default]
    Managed,
    /// Developer/debug mode used by `--api-url`; not exposed in the app UI.
    External,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    /// Rules such as `DOMAIN-SUFFIX,example.test,DIRECT` that are prepended to
    /// every generated config. Kept out of code so personal rules stay local.
    pub custom_direct_rules: Vec<String>,
    /// Last subscription address installed from the app. The root-owned
    /// `subscription-url.txt` remains the updater's source of truth; this copy
    /// only lets the settings window show the address when the root file is
    /// unreadable from the user session.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub subscription_url: Option<String>,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_settings_without_a_subscription_url_still_load() {
        let settings: AppSettings =
            serde_json::from_str(r#"{"custom_direct_rules":["DOMAIN,a.test,DIRECT"]}"#).unwrap();
        assert_eq!(settings.custom_direct_rules.len(), 1);
        assert!(settings.subscription_url.is_none());
    }

    #[test]
    fn missing_subscription_url_is_not_serialized() {
        let settings = AppSettings::default();
        let value: serde_json::Value = serde_json::to_value(&settings).unwrap();
        assert!(value.get("subscription_url").is_none());
    }
}
