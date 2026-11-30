//! UI-independent service layer for the managed meow core.

pub mod authorize;
pub mod config;
pub mod error;
pub mod installer;
pub mod launcher;
pub mod paths;
pub mod service;
pub mod settings;
pub mod subscription;
pub mod validate;

pub use authorize::run_as_admin;
pub use config::{ConfigError, ConfigOptions, RegionRule, build_config};
pub use error::ServiceError;
pub use installer::{
    InstallOutcome, InstallRequest, install, start, stop, uninstall, upgrade, write_install_request,
};
pub use launcher::run_core;
pub use paths::{
    BundlePaths, MAIN_LABEL, SUBSCRIPTION_LABEL, ServicePaths, user_data_dir,
    user_install_request_path, user_settings_path,
};
pub use service::{
    DEFAULT_API_PORT, InstalledManifest, ServiceController, ServiceState, core_version, is_root,
    probe_api, tun_present,
};
pub use settings::{AppSettings, ConnectionMode};
pub use subscription::{
    DownloadedSubscription, SubscriptionQuota, SubscriptionStatus, download_subscription,
    parse_subscription_userinfo, read_subscription_url, reconfigure, update_subscription,
    validate_subscription_url, write_options, write_options_file,
};
pub use validate::validate_config;
