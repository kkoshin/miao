//! Install/upgrade/uninstall the managed core and its launchd jobs.
//!
//! Binary paths are never taken from the request: `miaoctl install` copies the
//! signed binaries sitting next to itself. The request only carries config
//! choices.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::config::ConfigOptions;
use crate::error::ServiceError;
use crate::paths::{BundlePaths, MAIN_LABEL, SUBSCRIPTION_LABEL, ServicePaths};
use crate::service::{
    DEFAULT_API_PORT, InstalledManifest, core_version, is_root, launchctl, port_open, probe_api,
};
use crate::subscription::{
    SubscriptionQuota, build_subscription_config, download_subscription,
    normalize_subscription_url, validate_subscription_url, write_subscription_url,
};
use crate::validate::validate_config;

const MAIN_PLIST: &str = include_str!("resources/io.github.kkoshin.miao.plist");
const SUBSCRIPTION_PLIST: &str =
    include_str!("resources/io.github.kkoshin.miao.subscription.plist");

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct InstallRequest {
    pub subscription_url: Option<String>,
    pub config_file: Option<PathBuf>,
    pub direct_rules: Vec<String>,
    pub mixed_port: u16,
    pub api_port: u16,
    pub allow_missing_groups: bool,
    pub log_level: String,
}

impl Default for InstallRequest {
    fn default() -> Self {
        Self {
            subscription_url: None,
            config_file: None,
            direct_rules: Vec::new(),
            mixed_port: 7890,
            api_port: 9090,
            allow_missing_groups: false,
            log_level: "warning".to_string(),
        }
    }
}

impl InstallRequest {
    pub fn config_options(&self) -> ConfigOptions {
        ConfigOptions {
            mixed_port: self.mixed_port,
            api_port: self.api_port,
            direct_rules: self.direct_rules.clone(),
            allow_missing_groups: self.allow_missing_groups,
            log_level: self.log_level.clone(),
            ..ConfigOptions::default()
        }
    }

    fn validate(&self) -> Result<(), ServiceError> {
        if self.api_port == 0 || self.mixed_port == 0 {
            return Err(ServiceError::Installer("端口不能为 0".to_string()));
        }
        if self.subscription_url.is_none() && self.config_file.is_none() {
            return Err(ServiceError::Installer(
                "需要 subscription_url 或 config_file".to_string(),
            ));
        }
        if let Some(url) = &self.subscription_url {
            validate_subscription_url(url)?;
        }
        if let Some(path) = &self.config_file
            && !path.is_file()
        {
            return Err(ServiceError::Installer(format!(
                "配置文件不存在：{}",
                path.display()
            )));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct InstallOutcome {
    pub dry_run: bool,
    pub installed: bool,
    pub api_url: String,
    pub run_dir: PathBuf,
    pub core_version: Option<String>,
    pub config_changed: bool,
}

/// Write the app-to-installer request as a user-private file. `miaoctl`
/// validates every field; the request never chooses binary paths.
pub fn write_install_request(request: &InstallRequest) -> Result<PathBuf, ServiceError> {
    let path = crate::paths::user_install_request_path();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let temporary = temporary_path(&path);
    fs::write(&temporary, serde_json::to_vec_pretty(request)?)?;
    set_mode(&temporary, 0o600)?;
    fs::rename(&temporary, &path)?;
    Ok(path)
}

fn normalize_request(request: &InstallRequest) -> Result<InstallRequest, ServiceError> {
    let mut normalized = request.clone();
    if let Some(url) = &normalized.subscription_url {
        normalized.subscription_url = Some(normalize_subscription_url(url)?);
    }
    Ok(normalized)
}

pub fn install(
    paths: &ServicePaths,
    bundle: &BundlePaths,
    request: &InstallRequest,
    dry_run: bool,
    skip_launchctl: bool,
) -> Result<InstallOutcome, ServiceError> {
    let normalized = normalize_request(request)?;
    let request = &normalized;
    request.validate()?;

    let system = paths.root == ServicePaths::system().root;
    let skip_launchctl = skip_launchctl || !system;
    if !dry_run && system && !is_root() {
        return Err(ServiceError::NotRoot);
    }

    let api_url = format!("http://127.0.0.1:{}", request.api_port);

    if dry_run {
        if request.config_file.is_some() {
            validate_file_config(bundle, request)?;
        }
        return Ok(InstallOutcome {
            dry_run: true,
            installed: false,
            api_url,
            run_dir: paths.root.clone(),
            core_version: core_version(&bundle.core()),
            config_changed: false,
        });
    }

    let options = request.config_options();
    let (config, quota) = build_config_bytes(request, &options)?;
    validate_bytes(paths, bundle, &config)?;
    let config_changed = fs::read(paths.config_path())
        .map(|old| old != config)
        .unwrap_or(true);

    // Stop our jobs before replacing the binaries. Port checks below produce a
    // clear error if something else still owns the proxy/API ports.
    stop_labels(skip_launchctl)?;
    if !skip_launchctl {
        wait_for_ports(&[request.api_port, request.mixed_port])?;
    }

    create_layout(paths)?;

    copy_atomic(&bundle.core(), &paths.core_path(), 0o755)?;
    copy_atomic(&bundle.country(), &paths.country_path(), 0o644)?;
    copy_atomic(&bundle.miaoctl(), &paths.miaoctl_path(), 0o755)?;

    if let Some(url) = &request.subscription_url {
        write_subscription_url(&paths.subscription_url_path(), url)?;
    }
    write_json(&paths.options_path(), &options, 0o600)?;
    write_file(&paths.config_path(), &config, 0o600)?;

    write_plists(paths, request)?;

    if !skip_launchctl {
        start_launchd(paths, request.api_port)?;
    }

    let manifest = InstalledManifest {
        app_version: env!("CARGO_PKG_VERSION").to_string(),
        core_version: core_version(&paths.core_path()),
        installed_at_unix: now_unix(),
        api_port: request.api_port,
        mixed_port: request.mixed_port,
    };
    write_json(&paths.manifest_path(), &manifest, 0o644)?;
    match &quota {
        // Best effort: quota display must not fail the installation.
        Some(quota) => {
            let _ = quota.write(&paths.quota_path());
        }
        None => {
            // Do not keep a previous provider's usage around.
            let _ = fs::remove_file(paths.quota_path());
        }
    }

    Ok(InstallOutcome {
        dry_run: false,
        installed: true,
        api_url,
        run_dir: paths.root.clone(),
        core_version: manifest.core_version,
        config_changed,
    })
}

/// Replace the installed binaries while keeping config, subscription URL and
/// options. Used when the app ships a newer meow/miaoctl build.
pub fn upgrade(
    paths: &ServicePaths,
    bundle: &BundlePaths,
    skip_launchctl: bool,
) -> Result<InstallOutcome, ServiceError> {
    let system = paths.root == ServicePaths::system().root;
    let skip_launchctl = skip_launchctl || !system;
    if !skip_launchctl && !is_root() {
        return Err(ServiceError::NotRoot);
    }
    if !paths.config_path().is_file() {
        return Err(ServiceError::Installer(
            "内置内核尚未安装（缺少 config.yaml）".to_string(),
        ));
    }

    let options_text = fs::read_to_string(paths.options_path()).map_err(|_| {
        ServiceError::Installer("内置内核尚未安装（缺少 options.json）".to_string())
    })?;
    let options: ConfigOptions = serde_json::from_str(&options_text)?;
    let request = InstallRequest {
        api_port: options.api_port,
        mixed_port: options.mixed_port,
        ..InstallRequest::default()
    };

    stop_labels(skip_launchctl)?;
    if !skip_launchctl {
        wait_for_ports(&[options.api_port, options.mixed_port])?;
    }

    create_layout(paths)?;
    copy_atomic(&bundle.core(), &paths.core_path(), 0o755)?;
    copy_atomic(&bundle.country(), &paths.country_path(), 0o644)?;
    copy_atomic(&bundle.miaoctl(), &paths.miaoctl_path(), 0o755)?;
    write_plists(paths, &request)?;

    if !skip_launchctl {
        start_launchd(paths, options.api_port)?;
    }

    let manifest = InstalledManifest {
        app_version: env!("CARGO_PKG_VERSION").to_string(),
        core_version: core_version(&paths.core_path()),
        installed_at_unix: now_unix(),
        api_port: options.api_port,
        mixed_port: options.mixed_port,
    };
    write_json(&paths.manifest_path(), &manifest, 0o644)?;

    Ok(InstallOutcome {
        dry_run: false,
        installed: true,
        api_url: format!("http://127.0.0.1:{}", options.api_port),
        run_dir: paths.root.clone(),
        core_version: manifest.core_version,
        config_changed: false,
    })
}

pub fn uninstall(
    paths: &ServicePaths,
    purge: bool,
    skip_launchctl: bool,
) -> Result<(), ServiceError> {
    let system = paths.root == ServicePaths::system().root;
    let skip_launchctl = skip_launchctl || !system;
    if !skip_launchctl && !is_root() {
        return Err(ServiceError::NotRoot);
    }

    if !skip_launchctl {
        stop_labels(false)?;
    }
    let _ = fs::remove_file(paths.main_plist_path());
    let _ = fs::remove_file(paths.subscription_plist_path());
    // Manifest marks "managed install present"; without it status falls back
    // to not-installed even when config and logs are kept.
    let _ = fs::remove_file(paths.manifest_path());

    if purge {
        let _ = fs::remove_dir_all(&paths.root);
    }
    Ok(())
}

pub fn start(paths: &ServicePaths) -> Result<(), ServiceError> {
    if paths.root == ServicePaths::system().root && !is_root() {
        return Err(ServiceError::NotRoot);
    }
    let api_port = fs::read_to_string(paths.options_path())
        .ok()
        .and_then(|text| serde_json::from_str::<ConfigOptions>(&text).ok())
        .map(|options| options.api_port)
        .filter(|port| *port != 0)
        .unwrap_or(DEFAULT_API_PORT);

    // A previous uninstall/reset may have left the labels disabled. Always
    // stop first so bootstrap sees a clean state, then enable before bootstrap.
    stop_labels(false)?;
    start_launchd(paths, api_port)
}

pub fn stop(paths: &ServicePaths) -> Result<(), ServiceError> {
    if paths.root == ServicePaths::system().root && !is_root() {
        return Err(ServiceError::NotRoot);
    }
    stop_labels(false)
}

fn build_config_bytes(
    request: &InstallRequest,
    options: &ConfigOptions,
) -> Result<(Vec<u8>, Option<SubscriptionQuota>), ServiceError> {
    if let Some(path) = &request.config_file {
        let source = fs::read(path)?;
        return Ok((build_subscription_config(&source, options)?, None));
    }
    let url = request
        .subscription_url
        .as_ref()
        .ok_or_else(|| ServiceError::Installer("缺少订阅地址".to_string()))?;
    let subscription = download_subscription(url)?;
    Ok((
        build_subscription_config(&subscription.bytes, options)?,
        subscription.quota,
    ))
}

fn validate_file_config(
    bundle: &BundlePaths,
    request: &InstallRequest,
) -> Result<(), ServiceError> {
    let path = request
        .config_file
        .as_ref()
        .ok_or_else(|| ServiceError::Installer("缺少配置文件".to_string()))?;
    let source = fs::read(path)?;
    let config = build_subscription_config(&source, &request.config_options())?;

    // Dry-run may not have write access to the system run dir; validate from a
    // temporary file instead.
    let temporary = std::env::temp_dir().join(format!(
        "miao-config-{}-{}.yaml",
        std::process::id(),
        now_unix()
    ));
    write_file(&temporary, &config, 0o600)?;
    let result = validate_config(&bundle.core(), &run_dir_for(bundle), &temporary);
    let _ = fs::remove_file(&temporary);
    result
}

fn validate_bytes(
    paths: &ServicePaths,
    bundle: &BundlePaths,
    config: &[u8],
) -> Result<(), ServiceError> {
    fs::create_dir_all(paths.tmp_dir())?;
    set_mode(&paths.tmp_dir(), 0o700)?;
    let temporary = paths.tmp_dir().join("config.yaml.new");
    write_file(&temporary, config, 0o600)?;
    let result = validate_config(&bundle.core(), &run_dir_for(bundle), &temporary);
    let _ = fs::remove_file(&temporary);
    result
}

fn run_dir_for(bundle: &BundlePaths) -> PathBuf {
    bundle
        .country()
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| bundle.core_dir.clone())
}

fn create_layout(paths: &ServicePaths) -> Result<(), ServiceError> {
    fs::create_dir_all(paths.bin_dir())?;
    fs::create_dir_all(paths.log_dir())?;
    fs::create_dir_all(paths.tmp_dir())?;
    set_mode(&paths.root, 0o755)?;
    set_mode(&paths.bin_dir(), 0o755)?;
    set_mode(&paths.log_dir(), 0o755)?;
    set_mode(&paths.tmp_dir(), 0o700)?;
    Ok(())
}

fn stop_labels(skip_launchctl: bool) -> Result<(), ServiceError> {
    if skip_launchctl {
        return Ok(());
    }
    for label in [MAIN_LABEL, SUBSCRIPTION_LABEL] {
        launchctl(&["bootout", &format!("system/{label}")], true)?;
    }
    Ok(())
}

fn wait_for_ports(ports: &[u16]) -> Result<(), ServiceError> {
    for _ in 0..20 {
        if ports.iter().all(|port| !port_open(*port)) {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    let busy: Vec<String> = ports
        .iter()
        .filter(|port| port_open(**port))
        .map(u16::to_string)
        .collect();
    Err(ServiceError::Installer(format!(
        "端口仍被占用：{}。请先关闭占用该端口的程序（例如旧的代理服务）",
        busy.join(", ")
    )))
}

fn start_launchd(paths: &ServicePaths, api_port: u16) -> Result<(), ServiceError> {
    let main_label = format!("system/{MAIN_LABEL}");
    let subscription_label = format!("system/{SUBSCRIPTION_LABEL}");

    // launchctl bootstrap fails with "Input/output error" for a disabled label;
    // enable must happen first.
    launchctl(&["enable", &main_label], true)?;
    launchctl(
        &[
            "bootstrap",
            "system",
            paths
                .main_plist_path()
                .to_str()
                .ok_or_else(|| ServiceError::Installer("plist 路径不是 UTF-8".to_string()))?,
        ],
        false,
    )?;
    launchctl(&["kickstart", "-k", &main_label], false)?;

    wait_for_api(api_port, &paths.main_log_path())?;

    launchctl(&["enable", &subscription_label], true)?;
    launchctl(
        &[
            "bootstrap",
            "system",
            paths
                .subscription_plist_path()
                .to_str()
                .ok_or_else(|| ServiceError::Installer("plist 路径不是 UTF-8".to_string()))?,
        ],
        false,
    )?;
    launchctl(&["kickstart", "-k", &subscription_label], false)?;
    Ok(())
}

fn wait_for_api(api_port: u16, log_path: &Path) -> Result<(), ServiceError> {
    let url = format!("http://127.0.0.1:{api_port}");
    for _ in 0..120 {
        if probe_api(&url, None).is_some() {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(500));
    }

    Err(ServiceError::Installer(format!(
        "内核未在 60 秒内就绪；日志末尾：\n{}",
        log_tail(log_path)
    )))
}

fn log_tail(path: &Path) -> String {
    let Ok(text) = fs::read_to_string(path) else {
        return format!("（无法读取 {}）", path.display());
    };
    let lines: Vec<&str> = text.lines().rev().take(20).collect();
    lines.into_iter().rev().collect::<Vec<_>>().join("\n")
}

fn write_plists(paths: &ServicePaths, request: &InstallRequest) -> Result<(), ServiceError> {
    let miaoctl = xml_escape(&paths.miaoctl_path().to_string_lossy());
    let core = xml_escape(&paths.core_path().to_string_lossy());
    let run_dir = xml_escape(&paths.root.to_string_lossy());
    let config = xml_escape(&paths.config_path().to_string_lossy());
    let main_log = xml_escape(&paths.main_log_path().to_string_lossy());
    let update_log = xml_escape(&paths.update_log_path().to_string_lossy());
    let api = format!("http://127.0.0.1:{}", request.api_port);

    let main = MAIN_PLIST
        .replace("{{LABEL}}", MAIN_LABEL)
        .replace("{{MIAOCTL}}", &miaoctl)
        .replace("{{CORE}}", &core)
        .replace("{{RUN_DIR}}", &run_dir)
        .replace("{{CONFIG}}", &config)
        .replace("{{LOG}}", &main_log);
    write_file(&paths.main_plist_path(), main.as_bytes(), 0o644)?;

    let subscription = SUBSCRIPTION_PLIST
        .replace("{{LABEL}}", SUBSCRIPTION_LABEL)
        .replace("{{MIAOCTL}}", &miaoctl)
        .replace("{{RUN_DIR}}", &run_dir)
        .replace("{{CORE}}", &core)
        .replace("{{API}}", &xml_escape(&api))
        .replace("{{LOG}}", &update_log);
    write_file(
        &paths.subscription_plist_path(),
        subscription.as_bytes(),
        0o644,
    )?;
    Ok(())
}

fn xml_escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

fn copy_atomic(source: &Path, destination: &Path, mode: u32) -> Result<(), ServiceError> {
    if let Some(parent) = destination.parent() {
        fs::create_dir_all(parent)?;
    }
    let temporary = temporary_path(destination);
    fs::copy(source, &temporary)?;
    set_mode(&temporary, mode)?;
    set_root_owner(&temporary)?;
    fs::rename(&temporary, destination)?;
    Ok(())
}

/// `fs::copy` can preserve the source owner on macOS. A root daemon must not
/// execute a binary writable by the desktop user; claim copied binaries as
/// root:wheel when the installer runs as root.
fn set_root_owner(path: &Path) -> Result<(), ServiceError> {
    if is_root() {
        std::os::unix::fs::chown(path, Some(0), Some(0))?;
    }
    Ok(())
}

fn write_file(path: &Path, bytes: &[u8], mode: u32) -> Result<(), ServiceError> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let temporary = temporary_path(path);
    fs::write(&temporary, bytes)?;
    set_mode(&temporary, mode)?;
    fs::rename(&temporary, path)?;
    Ok(())
}

fn write_json<T: Serialize>(path: &Path, value: &T, mode: u32) -> Result<(), ServiceError> {
    write_file(path, &serde_json::to_vec_pretty(value)?, mode)
}

fn temporary_path(path: &Path) -> PathBuf {
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "tmp".to_string());
    path.with_file_name(format!(".{name}.tmp"))
}

fn set_mode(path: &Path, mode: u32) -> Result<(), ServiceError> {
    use std::os::unix::fs::PermissionsExt as _;
    fs::set_permissions(path, fs::Permissions::from_mode(mode))?;
    Ok(())
}

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
