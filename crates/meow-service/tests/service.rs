//! Integration tests that never touch launchd or the real root directories.

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use meow_service::{
    AppSettings, BundlePaths, ConnectionMode, InstallRequest, InstalledManifest, ServiceController,
    ServicePaths, ServiceState, install, uninstall, upgrade,
};

fn temp_dir(name: &str) -> PathBuf {
    let unique = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "meow-service-{name}-{}-{unique}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn set_exec(path: &Path) {
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

fn fake_bundle(root: &Path) -> BundlePaths {
    fake_bundle_version(root, "0.30.0")
}

fn fake_bundle_version(root: &Path, version: &str) -> BundlePaths {
    let core_dir = root.join("core");
    std::fs::create_dir_all(&core_dir).unwrap();
    let core = core_dir.join("meow");
    std::fs::write(
        &core,
        format!(
            "#!/bin/sh\nif [ \"$1\" = \"-v\" ]; then echo \"Meow Meta {version}\"; fi\nexit 0\n"
        ),
    )
    .unwrap();
    set_exec(&core);
    std::fs::write(core_dir.join("Country.mmdb"), b"fake").unwrap();
    std::fs::write(core_dir.join("meowctl"), b"fake").unwrap();
    BundlePaths::from_dir(core_dir).unwrap()
}

fn fixture() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/subscription.sanitized.yaml")
}

fn request() -> InstallRequest {
    InstallRequest {
        config_file: Some(fixture()),
        api_port: 19090,
        mixed_port: 17890,
        ..InstallRequest::default()
    }
}

#[test]
fn settings_round_trip_uses_private_permissions() {
    use std::os::unix::fs::PermissionsExt as _;

    let dir = temp_dir("settings");
    let path = dir.join("settings.json");
    let settings = AppSettings {
        mode: ConnectionMode::Managed,
        external_api_url: "http://127.0.0.1:19090".to_string(),
        external_secret: Some("secret".to_string()),
        custom_direct_rules: vec!["DOMAIN-SUFFIX,example.test,DIRECT".to_string()],
    };
    settings.save_to(&path).unwrap();

    let loaded = AppSettings::load_from(&path).unwrap();
    assert_eq!(loaded.mode, ConnectionMode::Managed);
    assert_eq!(loaded.external_api_url, "http://127.0.0.1:19090");
    assert_eq!(loaded.external_secret.as_deref(), Some("secret"));
    assert_eq!(
        std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o600
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn install_request_json_fills_defaults() {
    let request: InstallRequest =
        serde_json::from_str(r#"{"subscription_url":"https://example.test/sub"}"#).unwrap();
    assert_eq!(request.api_port, 9090);
    assert_eq!(request.mixed_port, 7890);
    assert_eq!(request.log_level, "warning");
    assert!(!request.takeover_headless);
}

#[test]
fn dry_run_validates_without_writing() {
    let dir = temp_dir("dry-run");
    let bundle = fake_bundle(&dir);
    let paths = ServicePaths::with_prefix(dir.join("prefix"));

    let outcome = install(&paths, &bundle, &request(), true, true).unwrap();
    assert!(outcome.dry_run);
    assert!(!outcome.installed);
    assert!(!paths.config_path().exists());
    assert!(!paths.main_plist_path().exists());

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn prefix_install_writes_config_plists_and_manifest() {
    use std::os::unix::fs::PermissionsExt as _;

    let dir = temp_dir("install");
    let bundle = fake_bundle(&dir);
    let paths = ServicePaths::with_prefix(dir.join("prefix"));

    let outcome = install(&paths, &bundle, &request(), false, true).unwrap();
    assert!(outcome.installed);
    assert!(outcome.config_changed);
    assert_eq!(outcome.api_url, "http://127.0.0.1:19090");

    assert!(paths.core_path().is_file());
    assert!(paths.country_path().is_file());
    assert!(paths.meowctl_path().is_file());
    assert!(paths.config_path().is_file());
    assert!(paths.options_path().is_file());
    assert!(paths.manifest_path().is_file());
    assert!(paths.main_plist_path().is_file());
    assert!(paths.subscription_plist_path().is_file());

    let config = std::fs::read_to_string(paths.config_path()).unwrap();
    assert!(config.contains("external-controller: 127.0.0.1:19090"));
    assert!(config.contains("stack: lwip"));

    let subscription_plist = std::fs::read_to_string(paths.subscription_plist_path()).unwrap();
    assert!(subscription_plist.contains("http://127.0.0.1:19090"));
    assert!(subscription_plist.contains("StartInterval"));

    let manifest: InstalledManifest =
        serde_json::from_str(&std::fs::read_to_string(paths.manifest_path()).unwrap()).unwrap();
    assert_eq!(manifest.api_port, 19090);
    assert_eq!(manifest.mixed_port, 17890);

    assert_eq!(
        std::fs::metadata(paths.config_path())
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o600
    );
    assert_eq!(
        std::fs::metadata(paths.manifest_path())
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o644
    );

    uninstall(&paths, true, true).unwrap();
    assert!(!paths.root.exists());
    assert!(!paths.main_plist_path().exists());

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn status_reports_old_headless_when_present() {
    let dir = temp_dir("status");
    let paths = ServicePaths::with_prefix(&dir);
    std::fs::create_dir_all(&paths.plist_dir).unwrap();
    std::fs::write(paths.old_headless_plist_path(), b"plist").unwrap();

    let controller = ServiceController::new(paths.clone(), None);
    assert_eq!(controller.status(None), ServiceState::OldHeadlessInstalled);
    assert!(!controller.managed_installed());

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn upgrade_preserves_config_and_records_new_core_version() {
    let dir = temp_dir("upgrade");
    let bundle = fake_bundle(&dir);
    let paths = ServicePaths::with_prefix(dir.join("prefix"));
    install(&paths, &bundle, &request(), false, true).unwrap();

    let config_before = std::fs::read(paths.config_path()).unwrap();
    let options_before = std::fs::read(paths.options_path()).unwrap();

    let new_bundle = fake_bundle_version(&dir.join("new"), "0.31.0");
    let outcome = upgrade(&paths, &new_bundle, true).unwrap();
    assert_eq!(outcome.core_version.as_deref(), Some("0.31.0"));
    assert!(!outcome.config_changed);
    assert_eq!(std::fs::read(paths.config_path()).unwrap(), config_before);
    assert_eq!(std::fs::read(paths.options_path()).unwrap(), options_before);

    let manifest: InstalledManifest =
        serde_json::from_str(&std::fs::read_to_string(paths.manifest_path()).unwrap()).unwrap();
    assert_eq!(manifest.core_version.as_deref(), Some("0.31.0"));
    assert!(!manifest.took_over_headless);

    uninstall(&paths, true, true).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn old_manifest_without_takeover_field_defaults_false() {
    let manifest: InstalledManifest = serde_json::from_str(
        r#"{"app_version":"0.1.0","core_version":"0.30.0","installed_at_unix":1,"api_port":9090,"mixed_port":7890}"#,
    )
    .unwrap();
    assert!(!manifest.took_over_headless);
}
