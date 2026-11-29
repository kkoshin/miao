//! Detection of the running/installed core and small launchd helpers.

use std::net::{SocketAddr, TcpStream};
use std::path::Path;
use std::process::Command;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::error::ServiceError;
use crate::paths::{BundlePaths, ServicePaths};

pub const DEFAULT_API_PORT: u16 = 9090;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct InstalledManifest {
    pub app_version: String,
    pub core_version: Option<String>,
    pub installed_at_unix: u64,
    pub api_port: u16,
    pub mixed_port: u16,
    #[serde(default)]
    pub took_over_headless: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum ServiceState {
    Checking,
    External {
        url: String,
        version: Option<String>,
    },
    ManagedRunning {
        version: Option<String>,
        manifest: Option<InstalledManifest>,
    },
    ManagedStopped {
        manifest: Option<InstalledManifest>,
    },
    NotInstalled,
    OldHeadlessInstalled,
    Failed {
        message: String,
    },
}

#[derive(Debug, Clone)]
pub struct ServiceController {
    pub paths: ServicePaths,
    pub bundle: Option<BundlePaths>,
}

impl ServiceController {
    pub fn system() -> Self {
        Self {
            paths: ServicePaths::system(),
            bundle: BundlePaths::discover().ok(),
        }
    }

    pub fn new(paths: ServicePaths, bundle: Option<BundlePaths>) -> Self {
        Self { paths, bundle }
    }

    /// Used by the offscreen example when no managed resources are staged.
    pub fn external_only() -> Self {
        Self {
            paths: ServicePaths::system(),
            bundle: None,
        }
    }

    pub fn manifest(&self) -> Option<InstalledManifest> {
        let text = std::fs::read_to_string(self.paths.manifest_path()).ok()?;
        serde_json::from_str(&text).ok()
    }

    pub fn managed_installed(&self) -> bool {
        self.paths.main_plist_path().is_file() || self.manifest().is_some()
    }

    pub fn old_headless_installed(&self) -> bool {
        self.paths.old_headless_plist_path().is_file()
    }

    pub fn managed_api_port(&self) -> u16 {
        self.manifest()
            .map(|manifest| manifest.api_port)
            .filter(|port| *port != 0)
            .unwrap_or(DEFAULT_API_PORT)
    }

    pub fn managed_api_url(&self) -> String {
        format!("http://127.0.0.1:{}", self.managed_api_port())
    }

    /// Probe the managed core, then the configured external endpoint, then
    /// report whether an old meow-headless install is present.
    pub fn status(&self, external: Option<(&str, Option<&str>)>) -> ServiceState {
        if self.managed_installed() {
            let url = self.managed_api_url();
            if let Some(version) = probe_api(&url, None) {
                return ServiceState::ManagedRunning {
                    version: Some(version),
                    manifest: self.manifest(),
                };
            }
            return ServiceState::ManagedStopped {
                manifest: self.manifest(),
            };
        }

        if let Some((url, secret)) = external
            && let Some(version) = probe_api(url, secret)
        {
            return ServiceState::External {
                url: url.to_string(),
                version: Some(version),
            };
        }

        if self.old_headless_installed() {
            return ServiceState::OldHeadlessInstalled;
        }

        ServiceState::NotInstalled
    }
}

/// Short-timeout readiness probe used by the UI. Returns None when the
/// endpoint is not a reachable meow API.
pub fn probe_api(url: &str, secret: Option<&str>) -> Option<String> {
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_millis(500))
        .timeout_read(Duration::from_secs(2))
        .timeout_write(Duration::from_secs(2))
        .build();
    let base = url.trim_end_matches('/');
    let mut request = agent
        .get(&format!("{base}/version"))
        .set("Accept", "application/json")
        .set("User-Agent", "meow-desktop-service/0.1");
    if let Some(secret) = secret.filter(|secret| !secret.is_empty()) {
        request = request.set("Authorization", &format!("Bearer {secret}"));
    }

    let body: serde_json::Value = request.call().ok()?.into_json().ok()?;
    Some(
        body.get("version")
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default()
            .to_string(),
    )
}

pub fn tun_present() -> bool {
    Command::new("/sbin/ifconfig")
        .output()
        .ok()
        .is_some_and(|output| String::from_utf8_lossy(&output.stdout).contains("198.18.0.1"))
}

pub fn core_version(core: &Path) -> Option<String> {
    let output = Command::new(core).arg("-v").output().ok()?;
    let text = String::from_utf8_lossy(&output.stdout);
    text.split_whitespace().last().map(str::to_owned)
}

pub fn is_root() -> bool {
    Command::new("/usr/bin/id")
        .arg("-u")
        .output()
        .ok()
        .and_then(|output| String::from_utf8(output.stdout).ok())
        .is_some_and(|uid| uid.trim() == "0")
}

pub fn port_open(port: u16) -> bool {
    TcpStream::connect_timeout(
        &SocketAddr::from(([127, 0, 0, 1], port)),
        Duration::from_millis(300),
    )
    .is_ok()
}

/// Best-effort `launchctl` wrapper. Missing services are not an error when
/// `ignore_missing` is true (bootout of an unloaded label).
pub fn launchctl(args: &[&str], ignore_missing: bool) -> Result<(), ServiceError> {
    let output = Command::new("/bin/launchctl").args(args).output()?;
    if output.status.success() || ignore_missing {
        return Ok(());
    }
    Err(ServiceError::Installer(format!(
        "launchctl {} 失败：{}",
        args.join(" "),
        String::from_utf8_lossy(&output.stderr).trim()
    )))
}
