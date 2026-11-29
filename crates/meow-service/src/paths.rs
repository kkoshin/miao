//! Fixed locations for the managed-core installation and bundled resources.

use std::path::{Path, PathBuf};

use crate::error::ServiceError;

pub const MAIN_LABEL: &str = "local.meow.desktop";
pub const SUBSCRIPTION_LABEL: &str = "local.meow.desktop.subscription";
pub const OLD_HEADLESS_LABEL: &str = "local.meow.headless";
pub const OLD_SUBSCRIPTION_LABEL: &str = "local.meow.subscription";

pub const RUN_DIR_NAME: &str = "meow-desktop";

#[derive(Debug, Clone)]
pub struct ServicePaths {
    pub root: PathBuf,
    pub plist_dir: PathBuf,
}

impl ServicePaths {
    /// Production paths: root-owned application support and system launchd.
    pub fn system() -> Self {
        Self::from_root(PathBuf::from("/Library/Application Support").join(RUN_DIR_NAME))
    }

    /// A root directory for tests or dry-run staging.
    pub fn with_prefix(prefix: impl AsRef<Path>) -> Self {
        let prefix = prefix.as_ref();
        Self {
            root: prefix
                .join("Library")
                .join("Application Support")
                .join(RUN_DIR_NAME),
            plist_dir: prefix.join("Library").join("LaunchDaemons"),
        }
    }

    /// Build a run-dir layout without assuming a prefix; used by `meowctl update`.
    pub fn from_root(root: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            plist_dir: PathBuf::from("/Library/LaunchDaemons"),
        }
    }

    pub fn bin_dir(&self) -> PathBuf {
        self.root.join("bin")
    }

    pub fn log_dir(&self) -> PathBuf {
        self.root.join("log")
    }

    pub fn tmp_dir(&self) -> PathBuf {
        self.root.join("tmp")
    }

    pub fn core_path(&self) -> PathBuf {
        self.bin_dir().join("meow")
    }

    pub fn meowctl_path(&self) -> PathBuf {
        self.bin_dir().join("meowctl")
    }

    pub fn country_path(&self) -> PathBuf {
        self.root.join("Country.mmdb")
    }

    pub fn config_path(&self) -> PathBuf {
        self.root.join("config.yaml")
    }

    pub fn options_path(&self) -> PathBuf {
        self.root.join("options.json")
    }

    pub fn subscription_url_path(&self) -> PathBuf {
        self.root.join("subscription-url.txt")
    }

    pub fn manifest_path(&self) -> PathBuf {
        self.root.join("manifest.json")
    }

    pub fn last_update_path(&self) -> PathBuf {
        self.root.join("last-update.json")
    }

    pub fn main_log_path(&self) -> PathBuf {
        self.log_dir().join("meow.log")
    }

    pub fn update_log_path(&self) -> PathBuf {
        self.log_dir().join("update.log")
    }

    pub fn main_plist_path(&self) -> PathBuf {
        self.plist_dir.join(format!("{MAIN_LABEL}.plist"))
    }

    pub fn subscription_plist_path(&self) -> PathBuf {
        self.plist_dir.join(format!("{SUBSCRIPTION_LABEL}.plist"))
    }

    pub fn old_headless_plist_path(&self) -> PathBuf {
        self.plist_dir.join(format!("{OLD_HEADLESS_LABEL}.plist"))
    }

    pub fn old_subscription_plist_path(&self) -> PathBuf {
        self.plist_dir
            .join(format!("{OLD_SUBSCRIPTION_LABEL}.plist"))
    }
}

/// Location of the binaries bundled inside `meow-desktop.app`.
#[derive(Debug, Clone)]
pub struct BundlePaths {
    pub core_dir: PathBuf,
}

impl BundlePaths {
    pub fn core(&self) -> PathBuf {
        self.core_dir.join("meow")
    }

    pub fn country(&self) -> PathBuf {
        let direct = self.core_dir.join("Country.mmdb");
        if direct.is_file() {
            return direct;
        }
        // Installed layouts keep the core in bin/ and Country.mmdb in the run
        // directory one level above.
        if let Some(parent) = self.core_dir.parent() {
            let sibling = parent.join("Country.mmdb");
            if sibling.is_file() {
                return sibling;
            }
        }
        direct
    }

    pub fn meowctl(&self) -> PathBuf {
        self.core_dir.join("meowctl")
    }

    /// Locate resources for the app: `Contents/Resources/core`, or the dev
    /// staging directory `target/dev-core`.
    pub fn discover() -> Result<Self, ServiceError> {
        if let Some(dir) = std::env::var_os("MEOW_CORE_DIR") {
            return Self::from_dir(PathBuf::from(dir));
        }

        let exe = std::env::current_exe()?;
        let parent = exe
            .parent()
            .ok_or_else(|| ServiceError::Bundle("无法定位可执行文件目录".to_string()))?;
        let candidates = [
            parent.join("../Resources/core"),
            parent.join("../dev-core"),
            parent.join("dev-core"),
        ];

        for candidate in &candidates {
            if candidate.join("meow").is_file() {
                return Self::from_dir(candidate.clone());
            }
        }

        Err(ServiceError::Bundle(format!(
            "找不到 bundled core；可用 MEOW_CORE_DIR 指定。尝试过：{}",
            candidates
                .iter()
                .map(|path| path.display().to_string())
                .collect::<Vec<_>>()
                .join(", ")
        )))
    }

    /// Used by `meowctl install`: copy the siblings of the running binary.
    /// Request JSON never gets to choose binary paths.
    pub fn from_current_exe() -> Result<Self, ServiceError> {
        let exe = std::env::current_exe()?;
        let parent = exe
            .parent()
            .ok_or_else(|| ServiceError::Bundle("无法定位 meowctl 所在目录".to_string()))?;
        Self::from_dir(parent.to_path_buf())
    }

    pub fn from_dir(dir: PathBuf) -> Result<Self, ServiceError> {
        for name in ["meow", "meowctl"] {
            if !dir.join(name).is_file() {
                return Err(ServiceError::Bundle(format!(
                    "{} 缺少 {}；开发环境先运行 make dev-core",
                    dir.display(),
                    name
                )));
            }
        }

        let bundle = Self { core_dir: dir };
        if !bundle.country().is_file() {
            return Err(ServiceError::Bundle(format!(
                "{} 缺少 Country.mmdb；开发环境先运行 make dev-core",
                bundle.core_dir.display()
            )));
        }
        Ok(bundle)
    }
}

pub fn user_data_dir() -> PathBuf {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    home.join("Library")
        .join("Application Support")
        .join(RUN_DIR_NAME)
}

pub fn user_settings_path() -> PathBuf {
    std::env::var_os("MEOW_DESKTOP_SETTINGS_PATH")
        .map(PathBuf::from)
        .unwrap_or_else(|| user_data_dir().join("settings.json"))
}

pub fn user_install_request_path() -> PathBuf {
    user_data_dir().join("install-request.json")
}
