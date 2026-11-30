//! Command line entry point for the managed-core tooling.

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use meow_core::{MeowClient, SwitchTarget, display_name, format_bytes, region_code};
use meow_service::{
    AGENT_CONFIG_FILE, AUDIT_FILE_NAME, AgentGrant, AgentScope, AuditEntry, BundlePaths,
    ConfigOptions, GroupDetail, GroupSummary, InstallRequest, McpServer, ProxyControl, ProxyError,
    ProxyStatusReport, ServiceController, ServicePaths, SubscriptionStatus, SwitchCommand,
    SwitchOutcome, TestReport, build_config, install, now_unix_ms, read_audit_tail, reconfigure,
    run_core, start, stop, tun_present, uninstall, update_subscription, upgrade, user_data_dir,
};
use serde::Serialize;
use std::time::{Duration, UNIX_EPOCH};

fn main() {
    if let Err(error) = run() {
        eprintln!("meowctl: {error:#}");
        std::process::exit(1);
    }
}

fn run() -> Result<()> {
    let mut args = std::env::args().skip(1);
    match args.next().as_deref() {
        Some("build-config") => build_config_cmd(args),
        Some("validate") => validate_cmd(args),
        Some("install") => install_cmd(args),
        Some("uninstall") => uninstall_cmd(args),
        Some("upgrade") => upgrade_cmd(args),
        Some("reconfigure") => reconfigure_cmd(args),
        Some("run") => run_cmd(args),
        Some("update") => update_cmd(args),
        Some("status") => status_cmd(args),
        Some("start") => start_cmd(args),
        Some("stop") => stop_cmd(args),
        Some("proxy") => proxy_cmd(args),
        Some("agent") => agent_cmd(args),
        Some("mcp") => mcp_cmd(args),
        Some("-h" | "--help") | None => {
            print_help();
            Ok(())
        }
        Some(other) => bail!("未知命令：{other}（使用 --help 查看用法）"),
    }
}

fn build_config_cmd(mut args: impl Iterator<Item = String>) -> Result<()> {
    let mut src: Option<PathBuf> = None;
    let mut dst: Option<PathBuf> = None;
    let mut options_path: Option<PathBuf> = None;
    let mut direct_rules: Vec<String> = Vec::new();
    let mut allow_missing_groups = false;
    let mut log_level: Option<String> = None;
    let mut mixed_port: Option<u16> = None;
    let mut api_port: Option<u16> = None;

    while let Some(argument) = args.next() {
        match argument.as_str() {
            "-h" | "--help" => {
                print_build_help();
                return Ok(());
            }
            "--options" => {
                options_path = Some(PathBuf::from(
                    args.next().context("--options 需要一个 JSON 文件路径")?,
                ));
            }
            "--direct-rule" => {
                direct_rules.push(args.next().context("--direct-rule 需要一个规则")?);
            }
            "--allow-missing-groups" => allow_missing_groups = true,
            "--log-level" => {
                log_level = Some(args.next().context("--log-level 需要一个值")?);
            }
            "--mixed-port" => {
                mixed_port = Some(parse_port(
                    args.next().context("--mixed-port 需要一个端口")?,
                    "--mixed-port",
                )?);
            }
            "--api-port" => {
                api_port = Some(parse_port(
                    args.next().context("--api-port 需要一个端口")?,
                    "--api-port",
                )?);
            }
            value if value.starts_with('-') => bail!("未知选项：{value}"),
            value => {
                if src.is_none() {
                    src = Some(PathBuf::from(value));
                } else if dst.is_none() {
                    dst = Some(PathBuf::from(value));
                } else {
                    bail!("多余的参数：{value}");
                }
            }
        }
    }

    let src = src.context("缺少 <src>")?;
    let dst = dst.context("缺少 <dst>")?;

    let mut options = match options_path {
        Some(path) => {
            let json = std::fs::read_to_string(&path)
                .with_context(|| format!("无法读取 options：{}", path.display()))?;
            serde_json::from_str(&json)
                .with_context(|| format!("无法解析 options JSON：{}", path.display()))?
        }
        None => ConfigOptions::default(),
    };

    for rule in direct_rules {
        if !options
            .direct_rules
            .iter()
            .any(|existing| existing == &rule)
        {
            options.direct_rules.push(rule);
        }
    }
    if allow_missing_groups {
        options.allow_missing_groups = true;
    }
    if let Some(level) = log_level {
        options.log_level = level;
    }
    if let Some(port) = mixed_port {
        options.mixed_port = port;
    }
    if let Some(port) = api_port {
        options.api_port = port;
    }

    let input =
        std::fs::read(&src).with_context(|| format!("无法读取订阅文件：{}", src.display()))?;
    let output = build_config(&input, &options)
        .with_context(|| format!("无法生成配置：{}", src.display()))?;
    std::fs::write(&dst, &output).with_context(|| format!("无法写入配置：{}", dst.display()))?;
    println!("已生成 {}", dst.display());
    Ok(())
}

fn validate_cmd(mut args: impl Iterator<Item = String>) -> Result<()> {
    let mut core: Option<PathBuf> = None;
    let mut run_dir: Option<PathBuf> = None;
    let mut config: Option<PathBuf> = None;

    while let Some(argument) = args.next() {
        match argument.as_str() {
            "-h" | "--help" => {
                print_validate_help();
                return Ok(());
            }
            "--core" => core = Some(PathBuf::from(args.next().context("--core 需要一个路径")?)),
            "--run-dir" => {
                run_dir = Some(PathBuf::from(
                    args.next().context("--run-dir 需要一个目录")?,
                ));
            }
            "--config" => {
                config = Some(PathBuf::from(args.next().context("--config 需要一个路径")?));
            }
            value => bail!("未知参数：{value}"),
        }
    }

    let core = core.context("缺少 --core")?;
    let run_dir = run_dir.context("缺少 --run-dir")?;
    let config = config.context("缺少 --config")?;

    meow_service::validate_config(&core, &run_dir, &config)?;
    println!("配置校验通过：{}", config.display());
    Ok(())
}

fn install_cmd(mut args: impl Iterator<Item = String>) -> Result<()> {
    let mut request_path: Option<PathBuf> = None;
    let mut prefix: Option<PathBuf> = None;
    let mut dry_run = false;
    let mut skip_launchctl = false;

    while let Some(argument) = args.next() {
        match argument.as_str() {
            "-h" | "--help" => {
                print_install_help();
                return Ok(());
            }
            "--request" => {
                request_path = Some(PathBuf::from(
                    args.next().context("--request 需要一个 JSON 文件路径")?,
                ));
            }
            "--prefix" => {
                prefix = Some(PathBuf::from(args.next().context("--prefix 需要一个目录")?));
            }
            "--dry-run" => dry_run = true,
            "--skip-launchctl" => skip_launchctl = true,
            value => bail!("未知参数：{value}"),
        }
    }

    let request_path = request_path.context("缺少 --request")?;
    let text = std::fs::read_to_string(&request_path)
        .with_context(|| format!("无法读取 request：{}", request_path.display()))?;
    let request: InstallRequest = serde_json::from_str(&text)
        .with_context(|| format!("无法解析 request JSON：{}", request_path.display()))?;

    let paths = prefix
        .map(ServicePaths::with_prefix)
        .unwrap_or_else(ServicePaths::system);
    let bundle = BundlePaths::from_current_exe()
        .context("meowctl 必须和 meow、Country.mmdb 放在同一目录（make dev-core）")?;

    let outcome = install(&paths, &bundle, &request, dry_run, skip_launchctl)?;
    println!("{}", serde_json::to_string_pretty(&outcome)?);
    Ok(())
}

fn uninstall_cmd(mut args: impl Iterator<Item = String>) -> Result<()> {
    let mut prefix: Option<PathBuf> = None;
    let mut purge = false;
    let mut skip_launchctl = false;

    while let Some(argument) = args.next() {
        match argument.as_str() {
            "-h" | "--help" => {
                println!(
                    "用法: meowctl uninstall [--purge] [--prefix <dir>] [--skip-launchctl]\n\n默认保留配置和日志；--purge 删除整个运行目录。"
                );
                return Ok(());
            }
            "--prefix" => {
                prefix = Some(PathBuf::from(args.next().context("--prefix 需要一个目录")?));
            }
            "--purge" => purge = true,
            "--skip-launchctl" => skip_launchctl = true,
            value => bail!("未知参数：{value}"),
        }
    }

    let paths = prefix
        .map(ServicePaths::with_prefix)
        .unwrap_or_else(ServicePaths::system);
    uninstall(&paths, purge, skip_launchctl)?;
    println!("已卸载{}", if purge { "并清理运行目录" } else { "" });
    Ok(())
}

fn upgrade_cmd(mut args: impl Iterator<Item = String>) -> Result<()> {
    let mut prefix: Option<PathBuf> = None;
    let mut skip_launchctl = false;

    while let Some(argument) = args.next() {
        match argument.as_str() {
            "-h" | "--help" => {
                println!(
                    "用法: meowctl upgrade [--prefix <dir>] [--skip-launchctl]\n\n用当前 bundle 里的 meow/meowctl 替换已安装内核，保留配置、订阅地址和 options。"
                );
                return Ok(());
            }
            "--prefix" => {
                prefix = Some(PathBuf::from(args.next().context("--prefix 需要一个目录")?));
            }
            "--skip-launchctl" => skip_launchctl = true,
            value => bail!("未知参数：{value}"),
        }
    }

    let paths = prefix
        .map(ServicePaths::with_prefix)
        .unwrap_or_else(ServicePaths::system);
    let bundle = BundlePaths::from_current_exe()
        .context("meowctl 必须和 meow、Country.mmdb 放在同一目录（make dev-core）")?;
    let outcome = upgrade(&paths, &bundle, skip_launchctl)?;
    println!("{}", serde_json::to_string_pretty(&outcome)?);
    Ok(())
}

fn reconfigure_cmd(mut args: impl Iterator<Item = String>) -> Result<()> {
    let mut options_path: Option<PathBuf> = None;
    let mut run_dir: Option<PathBuf> = None;
    let mut core: Option<PathBuf> = None;
    let mut api: Option<String> = None;
    let mut secret: Option<String> = None;

    while let Some(argument) = args.next() {
        match argument.as_str() {
            "-h" | "--help" => {
                println!(
                    "用法: meowctl reconfigure --options <json> --run-dir <dir> --core <path> [--api <url>] [--secret <s>]\n\n读取已有的 root 订阅地址，用新的 options 重建、校验并热加载配置。"
                );
                return Ok(());
            }
            "--options" => {
                options_path = Some(PathBuf::from(
                    args.next().context("--options 需要一个路径")?,
                ));
            }
            "--run-dir" => {
                run_dir = Some(PathBuf::from(
                    args.next().context("--run-dir 需要一个目录")?,
                ));
            }
            "--core" => core = Some(PathBuf::from(args.next().context("--core 需要一个路径")?)),
            "--api" => api = Some(args.next().context("--api 需要一个 URL")?),
            "--secret" => secret = Some(args.next().context("--secret 需要一个值")?),
            value => bail!("未知参数：{value}"),
        }
    }

    let options_path = options_path.context("缺少 --options")?;
    let run_dir = run_dir.context("缺少 --run-dir")?;
    let core = core.context("缺少 --core")?;
    let text = std::fs::read_to_string(&options_path)
        .with_context(|| format!("无法读取 options：{}", options_path.display()))?;
    let options: ConfigOptions = serde_json::from_str(&text)?;
    let api = api.unwrap_or_else(|| format!("http://127.0.0.1:{}", options.api_port));
    let paths = ServicePaths::from_root(run_dir);

    let status = reconfigure(&paths, &options, &core, &api, secret.as_deref())?;
    println!("{}", serde_json::to_string_pretty(&status)?);
    Ok(())
}

fn run_cmd(mut args: impl Iterator<Item = String>) -> Result<()> {
    let mut core: Option<PathBuf> = None;
    let mut run_dir: Option<PathBuf> = None;
    let mut config: Option<PathBuf> = None;

    while let Some(argument) = args.next() {
        match argument.as_str() {
            "-h" | "--help" => {
                println!(
                    "用法: meowctl run --core <path> --run-dir <dir> --config <path>\n\n由 LaunchDaemon 以 root 运行：等待物理默认路由后 exec meow。"
                );
                return Ok(());
            }
            "--core" => core = Some(PathBuf::from(args.next().context("--core 需要一个路径")?)),
            "--run-dir" => {
                run_dir = Some(PathBuf::from(
                    args.next().context("--run-dir 需要一个目录")?,
                ));
            }
            "--config" => {
                config = Some(PathBuf::from(args.next().context("--config 需要一个路径")?));
            }
            value => bail!("未知参数：{value}"),
        }
    }

    let core = core.context("缺少 --core")?;
    let run_dir = run_dir.context("缺少 --run-dir")?;
    let config = config.context("缺少 --config")?;
    run_core(&core, &run_dir, &config)?;
    Ok(())
}

fn update_cmd(mut args: impl Iterator<Item = String>) -> Result<()> {
    let mut run_dir: Option<PathBuf> = None;
    let mut core: Option<PathBuf> = None;
    let mut api: Option<String> = None;
    let mut secret: Option<String> = None;

    while let Some(argument) = args.next() {
        match argument.as_str() {
            "-h" | "--help" => {
                println!(
                    "用法: meowctl update --run-dir <dir> --core <path> [--api <url>] [--secret <s>]\n\n读取 root 订阅地址，生成/校验/热加载配置。通常由 subscription LaunchDaemon 调用。"
                );
                return Ok(());
            }
            "--run-dir" => {
                run_dir = Some(PathBuf::from(
                    args.next().context("--run-dir 需要一个目录")?,
                ));
            }
            "--core" => core = Some(PathBuf::from(args.next().context("--core 需要一个路径")?)),
            "--api" => api = Some(args.next().context("--api 需要一个 URL")?),
            "--secret" => secret = Some(args.next().context("--secret 需要一个值")?),
            value => bail!("未知参数：{value}"),
        }
    }

    let run_dir = run_dir.context("缺少 --run-dir")?;
    let core = core.context("缺少 --core")?;
    let paths = ServicePaths::from_root(run_dir);
    let options_text = std::fs::read_to_string(paths.options_path())
        .with_context(|| format!("无法读取 {}", paths.options_path().display()))?;
    let options: ConfigOptions = serde_json::from_str(&options_text)?;
    let api = api.unwrap_or_else(|| format!("http://127.0.0.1:{}", options.api_port));

    let status = update_subscription(&paths, &options, &core, &api, secret.as_deref())?;
    println!("{}", serde_json::to_string_pretty(&status)?);
    Ok(())
}

fn status_cmd(mut args: impl Iterator<Item = String>) -> Result<()> {
    let mut prefix: Option<PathBuf> = None;
    let mut json = false;
    let mut external_url = "http://127.0.0.1:9090".to_string();
    let mut secret: Option<String> = None;

    while let Some(argument) = args.next() {
        match argument.as_str() {
            "-h" | "--help" => {
                println!(
                    "用法: meowctl status [--json] [--prefix <dir>] [--external-url <url>] [--secret <s>]"
                );
                return Ok(());
            }
            "--prefix" => {
                prefix = Some(PathBuf::from(args.next().context("--prefix 需要一个目录")?));
            }
            "--json" => json = true,
            "--external-url" => {
                external_url = args.next().context("--external-url 需要一个 URL")?;
            }
            "--secret" => secret = Some(args.next().context("--secret 需要一个值")?),
            value => bail!("未知参数：{value}"),
        }
    }

    let paths = prefix
        .map(ServicePaths::with_prefix)
        .unwrap_or_else(ServicePaths::system);
    let controller = ServiceController::new(paths.clone(), BundlePaths::discover().ok());
    let state = controller.status(Some((&external_url, secret.as_deref())));
    let last_update = SubscriptionStatus::read(&paths.last_update_path());
    let tun = tun_present();

    if json {
        let report = StatusReport {
            state: &state,
            last_update: &last_update,
            tun,
            api_url: external_url,
            run_dir: &paths.root,
        };
        println!("{}", serde_json::to_string_pretty(&report)?);
        return Ok(());
    }

    println!("服务    {}", describe_state(&state));
    println!("运行目录 {}", paths.root.display());
    println!("配置    {}", paths.config_path().display());
    println!("API     {}", external_url);
    if let Some(update) = &last_update {
        let suffix = if let Some(error) = &update.error {
            format!("失败：{error}")
        } else if update.changed {
            "成功（配置有更新）".to_string()
        } else {
            "成功（配置无变化）".to_string()
        };
        println!("订阅    上次检查 {}：{}", update.checked_at_unix, suffix);
    } else {
        println!("订阅    尚无更新记录");
    }
    println!("TUN     {}", if tun { "已启用" } else { "未启用" });
    Ok(())
}

fn start_cmd(mut args: impl Iterator<Item = String>) -> Result<()> {
    let prefix = parse_optional_prefix(&mut args)?;
    let paths = prefix
        .map(ServicePaths::with_prefix)
        .unwrap_or_else(ServicePaths::system);
    start(&paths)?;
    println!("已启动 {}", paths.main_plist_path().display());
    Ok(())
}

fn stop_cmd(mut args: impl Iterator<Item = String>) -> Result<()> {
    let prefix = parse_optional_prefix(&mut args)?;
    let paths = prefix
        .map(ServicePaths::with_prefix)
        .unwrap_or_else(ServicePaths::system);
    stop(&paths)?;
    println!("已停止");
    Ok(())
}

fn parse_optional_prefix(args: &mut impl Iterator<Item = String>) -> Result<Option<PathBuf>> {
    let mut prefix = None;
    while let Some(argument) = args.next() {
        match argument.as_str() {
            "-h" | "--help" => {
                println!("用法: [--prefix <dir>]");
                std::process::exit(0);
            }
            "--prefix" => {
                prefix = Some(PathBuf::from(args.next().context("--prefix 需要一个目录")?));
            }
            value => bail!("未知参数：{value}"),
        }
    }
    Ok(prefix)
}

#[derive(Serialize)]
struct StatusReport<'a> {
    state: &'a meow_service::ServiceState,
    last_update: &'a Option<SubscriptionStatus>,
    tun: bool,
    api_url: String,
    run_dir: &'a Path,
}

fn describe_state(state: &meow_service::ServiceState) -> String {
    use meow_service::ServiceState;
    match state {
        ServiceState::Checking => "检查中".to_string(),
        ServiceState::External { url, version } => format!(
            "外部服务 {url} {}",
            version.as_deref().unwrap_or("(未知版本)")
        ),
        ServiceState::ManagedRunning { version, .. } => format!(
            "内置内核运行中 {}",
            version.as_deref().unwrap_or("(未知版本)")
        ),
        ServiceState::ManagedStopped { .. } => "内置内核已安装但未运行".to_string(),
        ServiceState::NotInstalled => "未安装".to_string(),
        ServiceState::Failed { message } => format!("失败：{message}"),
    }
}

fn parse_port(value: String, flag: &str) -> Result<u16> {
    value
        .parse::<u16>()
        .with_context(|| format!("{flag} 不是有效端口：{value}"))
}

#[derive(Debug, Default)]
struct ProxyCommon {
    api: Option<String>,
    secret: Option<String>,
    prefix: Option<PathBuf>,
    json: bool,
}

impl ProxyCommon {
    fn api_override(&self) -> Option<String> {
        self.api.clone().or_else(|| {
            std::env::var("MEOW_API_URL")
                .ok()
                .filter(|value| !value.trim().is_empty())
        })
    }

    fn secret_value(&self) -> Option<String> {
        self.secret.clone().or_else(|| {
            std::env::var("MEOW_API_SECRET")
                .ok()
                .filter(|value| !value.is_empty())
        })
    }
}

fn proxy_cmd(mut args: impl Iterator<Item = String>) -> Result<()> {
    match args.next().as_deref() {
        Some("status") => proxy_status_cmd(args),
        Some("list") => proxy_list_cmd(args),
        Some("test") => proxy_test_cmd(args),
        Some("switch") => proxy_switch_cmd(args),
        Some("audit") => proxy_audit_cmd(args),
        Some("-h" | "--help") | None => {
            print_proxy_help();
            Ok(())
        }
        Some(other) => bail!("未知 proxy 命令：{other}（使用 meowctl proxy --help 查看用法）"),
    }
}

fn proxy_status_cmd(mut args: impl Iterator<Item = String>) -> Result<()> {
    let mut common = ProxyCommon::default();
    while let Some(argument) = args.next() {
        if matches!(argument.as_str(), "-h" | "--help") {
            print_proxy_help();
            return Ok(());
        }
        if parse_common_flag(&argument, &mut args, &mut common)? {
            continue;
        }
        bail!("未知参数：{argument}");
    }

    let (control, controller) = match proxy_context(&common) {
        Ok(value) => value,
        Err(error) => exit_proxy_error(common.json, &error),
    };
    let state = controller.status(Some((control.api_url(), common.secret_value().as_deref())));
    finish_proxy(common.json, control.status(state), print_proxy_status)
}

fn proxy_list_cmd(mut args: impl Iterator<Item = String>) -> Result<()> {
    let mut common = ProxyCommon::default();
    let mut group: Option<String> = None;
    let mut region: Option<String> = None;
    let mut full = false;

    while let Some(argument) = args.next() {
        if matches!(argument.as_str(), "-h" | "--help") {
            print_proxy_help();
            return Ok(());
        }
        if parse_common_flag(&argument, &mut args, &mut common)? {
            continue;
        }
        match argument.as_str() {
            "--group" => group = Some(take_value(&mut args, "--group")?),
            "--region" => region = Some(take_value(&mut args, "--region")?),
            "--full" => full = true,
            other => bail!("未知参数：{other}"),
        }
    }

    let (control, _) = match proxy_context(&common) {
        Ok(value) => value,
        Err(error) => exit_proxy_error(common.json, &error),
    };

    if group.is_some() || region.is_some() || full {
        let result = control.group_detail(group.as_deref(), region.as_deref(), full);
        finish_proxy(common.json, result, print_group_detail)
    } else {
        finish_proxy(common.json, control.group_summaries(), |groups| {
            print_group_list(groups)
        })
    }
}

fn proxy_test_cmd(mut args: impl Iterator<Item = String>) -> Result<()> {
    let mut common = ProxyCommon::default();
    let mut group: Option<String> = None;
    let mut timeout_ms = 5000u32;

    while let Some(argument) = args.next() {
        if matches!(argument.as_str(), "-h" | "--help") {
            print_proxy_help();
            return Ok(());
        }
        if parse_common_flag(&argument, &mut args, &mut common)? {
            continue;
        }
        match argument.as_str() {
            "--group" => group = Some(take_value(&mut args, "--group")?),
            "--timeout" => {
                let value = take_value(&mut args, "--timeout")?;
                timeout_ms = value
                    .parse::<u32>()
                    .with_context(|| format!("--timeout 不是有效毫秒数：{value}"))?;
            }
            other => bail!("未知参数：{other}"),
        }
    }

    let (control, _) = match proxy_context(&common) {
        Ok(value) => value,
        Err(error) => exit_proxy_error(common.json, &error),
    };
    finish_proxy(
        common.json,
        control.test_group(group.as_deref(), timeout_ms),
        print_test,
    )
}

fn proxy_switch_cmd(mut args: impl Iterator<Item = String>) -> Result<()> {
    let mut common = ProxyCommon::default();
    let mut group: Option<String> = None;
    let mut node: Option<String> = None;
    let mut region: Option<String> = None;
    let mut fastest = false;
    let mut test = false;
    let mut dry_run = false;
    let mut force = false;
    let mut timeout_ms = 5000u32;

    while let Some(argument) = args.next() {
        if matches!(argument.as_str(), "-h" | "--help") {
            print_proxy_help();
            return Ok(());
        }
        if parse_common_flag(&argument, &mut args, &mut common)? {
            continue;
        }
        match argument.as_str() {
            "--group" => group = Some(take_value(&mut args, "--group")?),
            "--node" => node = Some(take_value(&mut args, "--node")?),
            "--region" => region = Some(take_value(&mut args, "--region")?),
            "--fastest" => fastest = true,
            "--test" => test = true,
            "--dry-run" => dry_run = true,
            "--force" => force = true,
            "--timeout" => {
                let value = take_value(&mut args, "--timeout")?;
                timeout_ms = value
                    .parse::<u32>()
                    .with_context(|| format!("--timeout 不是有效毫秒数：{value}"))?;
            }
            other => bail!("未知参数：{other}"),
        }
    }

    let target = match (node, region, fastest) {
        (Some(node), None, false) => SwitchTarget::Node(node),
        (None, Some(region), true) => SwitchTarget::FastestInRegion(region),
        (None, Some(region), false) => SwitchTarget::Region(region),
        (None, None, true) => SwitchTarget::Fastest,
        (None, None, false) => bail!("需要 --node、--region 或 --fastest 之一"),
        (Some(_), _, _) => bail!("--node 不能与 --region 或 --fastest 同时使用"),
    };

    let command = SwitchCommand {
        group,
        target,
        dry_run,
        force,
        test,
        test_timeout_ms: timeout_ms,
    };

    let (control, _) = match proxy_context(&common) {
        Ok(value) => value,
        Err(error) => exit_proxy_error(common.json, &error),
    };
    finish_proxy(common.json, control.switch(&command), print_switch)
}

fn proxy_audit_cmd(mut args: impl Iterator<Item = String>) -> Result<()> {
    let mut common = ProxyCommon::default();
    let mut tail = 20usize;

    while let Some(argument) = args.next() {
        if matches!(argument.as_str(), "-h" | "--help") {
            print_proxy_help();
            return Ok(());
        }
        if parse_common_flag(&argument, &mut args, &mut common)? {
            continue;
        }
        match argument.as_str() {
            "--tail" => {
                let value = take_value(&mut args, "--tail")?;
                tail = value
                    .parse::<usize>()
                    .with_context(|| format!("--tail 不是有效条数：{value}"))?;
            }
            other => bail!("未知参数：{other}"),
        }
    }

    let path = user_data_dir().join(AUDIT_FILE_NAME);
    let entries = read_audit_tail(&path, tail);
    if common.json {
        println!("{}", serde_json::to_string_pretty(&entries)?);
    } else {
        print_audit(&entries, &path);
    }
    Ok(())
}

fn proxy_context(
    common: &ProxyCommon,
) -> std::result::Result<(ProxyControl, ServiceController), ProxyError> {
    let paths = common
        .prefix
        .clone()
        .map(ServicePaths::with_prefix)
        .unwrap_or_else(ServicePaths::system);
    let controller = ServiceController::new(paths.clone(), BundlePaths::discover().ok());
    let api = common
        .api_override()
        .unwrap_or_else(|| controller.managed_api_url());
    let secret = common.secret_value();
    let client = MeowClient::new(api)?.with_secret(secret);
    Ok((ProxyControl::user_default(client, paths), controller))
}

fn parse_common_flag(
    argument: &str,
    args: &mut impl Iterator<Item = String>,
    common: &mut ProxyCommon,
) -> Result<bool> {
    match argument {
        "--api" => common.api = Some(take_value(args, "--api")?),
        "--secret" => common.secret = Some(take_value(args, "--secret")?),
        "--prefix" => common.prefix = Some(PathBuf::from(take_value(args, "--prefix")?)),
        "--json" => common.json = true,
        _ => return Ok(false),
    }
    Ok(true)
}

fn take_value(args: &mut impl Iterator<Item = String>, flag: &str) -> Result<String> {
    args.next().with_context(|| format!("{flag} 需要一个值"))
}

fn finish_proxy<T, F>(
    json: bool,
    result: std::result::Result<T, ProxyError>,
    print_human: F,
) -> Result<()>
where
    T: Serialize,
    F: FnOnce(&T),
{
    match result {
        Ok(value) => {
            if json {
                println!("{}", serde_json::to_string_pretty(&value)?);
            } else {
                print_human(&value);
            }
            Ok(())
        }
        Err(error) => exit_proxy_error(json, &error),
    }
}

fn exit_proxy_error(json: bool, error: &ProxyError) -> ! {
    if json {
        let payload = serde_json::json!({
            "ok": false,
            "error": {
                "code": error.code(),
                "message": error.to_string(),
            }
        });
        eprintln!("{payload}");
    } else {
        eprintln!("meowctl: {error}");
    }
    std::process::exit(error.exit_code());
}

fn node_label(name: &str) -> String {
    match region_code(name) {
        Some(code) => format!("{code} {}", display_name(name)),
        None => display_name(name),
    }
}

fn chain_label(chain: &[String]) -> String {
    if chain.is_empty() {
        "—".to_string()
    } else {
        chain
            .iter()
            .map(|name| node_label(name))
            .collect::<Vec<_>>()
            .join(" -> ")
    }
}

fn format_unix(unix: u64) -> String {
    if unix == 0 {
        return "—".to_string();
    }
    chrono::DateTime::<chrono::Local>::from(UNIX_EPOCH + Duration::from_secs(unix))
        .format("%Y-%m-%d %H:%M")
        .to_string()
}

fn print_proxy_status(report: &ProxyStatusReport) {
    println!("服务     {}", describe_state(&report.service));
    println!("API      {}", report.api_url);
    println!(
        "内核     {} · {}",
        report.version.as_deref().unwrap_or("未知"),
        report.mode.as_deref().unwrap_or("未知模式")
    );
    println!(
        "主组     {}",
        report.primary_group.as_deref().unwrap_or("—")
    );
    println!("出口     {}", chain_label(&report.chain));
    if let Some(latency) = report.latency_ms {
        println!("延迟     {latency} ms");
    }
    println!("代理组   {}", report.groups);
    println!("节点     {}", report.nodes);
    if let Some(quota) = &report.quota {
        let mut parts = Vec::new();
        if let Some(remaining) = &quota.remaining {
            parts.push(format!("剩余 {remaining}"));
        }
        if let Some(expiry) = &quota.expiry {
            parts.push(format!("到期 {expiry}"));
        }
        if !parts.is_empty() {
            println!("额度     {}", parts.join(" · "));
        }
    }
    if let Some(traffic) = &report.traffic {
        println!(
            "本次流量 ↓ {}  ↑ {}",
            format_bytes(traffic.download_bytes),
            format_bytes(traffic.upload_bytes)
        );
    }
    match &report.last_update {
        Some(update) => {
            let status = if let Some(error) = &update.error {
                format!("失败：{error}")
            } else if update.changed {
                "成功 · 配置有更新".to_string()
            } else {
                "成功 · 配置无变化".to_string()
            };
            println!(
                "订阅     {}（{status}）",
                format_unix(update.checked_at_unix)
            );
        }
        None => println!("订阅     尚无更新记录"),
    }
    println!("TUN      {}", if report.tun { "已启用" } else { "未启用" });
}

fn print_group_list(groups: &[GroupSummary]) {
    for group in groups {
        println!(
            "{:<18} {:<10} {:<4} 当前 {}（{} 个成员）",
            group.name,
            group.kind,
            if group.selector { "手动" } else { "自动" },
            group
                .current
                .as_deref()
                .map(node_label)
                .unwrap_or_else(|| "—".to_string()),
            group.members
        );
    }
}

fn print_group_detail(detail: &GroupDetail) {
    println!(
        "代理组 {}（{}，{}，当前 {}，{} 个成员）",
        detail.group.name,
        detail.group.kind,
        if detail.group.selector {
            "手动选择"
        } else {
            "只读"
        },
        detail
            .group
            .current
            .as_deref()
            .map(node_label)
            .unwrap_or_else(|| "—".to_string()),
        detail.group.members
    );
    if !detail.nodes.is_empty() {
        for node in &detail.nodes {
            let marker = if node.selected { "*" } else { " " };
            println!(
                "{marker} {:<6} {:>6}  {}{}",
                node.region.as_deref().unwrap_or("--"),
                node.latency_ms
                    .map(|ms| format!("{ms} ms"))
                    .unwrap_or_else(|| "—".to_string()),
                node.display_name,
                if node.is_group { "（组）" } else { "" }
            );
        }
    } else {
        for region in &detail.regions {
            println!(
                "{:<6} {:>3} 个  最低 {:<8} 当前 {}",
                region.region,
                region.count,
                region
                    .best_latency_ms
                    .map(|ms| format!("{ms} ms"))
                    .unwrap_or_else(|| "—".to_string()),
                region
                    .current
                    .as_deref()
                    .map(node_label)
                    .unwrap_or_else(|| "—".to_string())
            );
        }
    }
}

fn print_test(report: &TestReport) {
    println!(
        "测速 {}：成功 {} / {}",
        report.group, report.succeeded, report.tested
    );
    for node in &report.results {
        println!(
            "{:>6} ms  {:<6} {}{}",
            node.latency_ms,
            node.region.as_deref().unwrap_or("--"),
            node.display_name,
            if node.selected { "  （当前）" } else { "" }
        );
    }
}

fn print_switch(outcome: &SwitchOutcome) {
    if outcome.dry_run {
        if outcome.changed {
            println!("将切换：{}", chain_label(&outcome.chain));
            if let Some(latency) = outcome.latency_ms {
                println!("预计延迟 {latency} ms");
            }
        } else {
            println!(
                "无需切换：{} 已选中 {}",
                outcome.group,
                node_label(&outcome.node)
            );
        }
        return;
    }

    if !outcome.changed {
        println!(
            "未变更：{} 已选中 {}",
            outcome.group,
            node_label(&outcome.node)
        );
        return;
    }

    println!("已切换：{}", chain_label(&outcome.chain));
    if let Some(latency) = outcome.latency_ms {
        println!("延迟     {latency} ms");
    }
    match outcome.verified {
        Some(true) => println!("验证     已确认"),
        Some(false) => println!("验证     未确认"),
        None => {}
    }
    if let Some(warning) = &outcome.warning {
        println!("提示     {warning}");
    }
}

fn print_audit(entries: &[AuditEntry], path: &Path) {
    if entries.is_empty() {
        println!("暂无审计记录（{}）", path.display());
        return;
    }
    for entry in entries {
        let at = chrono::DateTime::<chrono::Local>::from(
            UNIX_EPOCH + Duration::from_millis(entry.at_unix_ms),
        )
        .format("%m-%d %H:%M:%S");
        let group = entry
            .group
            .as_deref()
            .map(|group| format!(" [{group}]"))
            .unwrap_or_default();
        let node = entry
            .node
            .as_deref()
            .map(|node| format!(" -> {}", node_label(node)))
            .unwrap_or_default();
        let verified = match entry.verified {
            Some(true) => " 已确认",
            Some(false) => " 未确认",
            None => "",
        };
        let error = entry
            .error
            .as_deref()
            .map(|error| format!("  {error}"))
            .unwrap_or_default();
        let summary = entry
            .summary
            .as_deref()
            .map(|summary| format!("  {summary}"))
            .unwrap_or_default();
        println!(
            "{at}  {}({})  {}{group}{node}  {}{verified}{summary}{error}",
            entry.actor,
            entry.pid,
            audit_action_label(&entry.action),
            audit_result_label(&entry.result),
        );
    }
}

fn audit_action_label(action: &str) -> &str {
    match action {
        "switch" => "切换",
        "test" => "测速",
        "rules_add" => "添加规则",
        "rules_remove" => "删除规则",
        "rules_apply" => "应用规则",
        other => other,
    }
}

fn audit_result_label(result: &str) -> &str {
    match result {
        "ok" => "",
        "unchanged" => "无需变更  ",
        "dry_run" => "预演  ",
        "error" => "失败  ",
        other => other,
    }
}

fn print_proxy_help() {
    println!(
        "meowctl proxy — 查询与切换代理节点（无需 root）

用法:
  meowctl proxy status [--json] [--api <url>] [--secret <s>] [--prefix <dir>]
  meowctl proxy list [--group <name>] [--region <q>] [--full] [--json] [公共选项]
  meowctl proxy test [--group <name>] [--timeout <ms>] [--json] [公共选项]
  meowctl proxy switch [--group <name>] (--node <name> | --region <q> [--fastest] | --fastest)
                       [--test] [--dry-run] [--force] [--timeout <ms>] [--json] [公共选项]
  meowctl proxy audit [--tail <n>] [--json]

公共选项:
  --api <url>       覆盖 API 地址（默认读取 manifest 或 127.0.0.1:9090）
  --secret <s>      API Bearer token（仅开发/调试）
  --prefix <dir>    测试用的安装前缀
  --json            输出机器可读 JSON

说明:
  - 只允许在 Selector（手动选择）组中切换，自动组由内核管理。
  - --region 接受 HK/TW/US 等代码，或 香港/台湾/taiwan 等名称。
  - 一个区域匹配多个节点时，用 --fastest（选延迟最低）或 --node 精确指定。
  - --test 先做组测速，再按结果选择最快节点；只能和 --fastest 一起使用。
  - --force 跳过切换冷却（默认两次变更之间至少间隔 2 秒）。
  - 切换后用新快照验证结果；--dry-run 只解析和展示计划。
  - 审计写入 ~/Library/Application Support/meow-desktop/{}。
  - 环境变量 MEOW_AGENT 可作为审计中的调用方名称（例如 claude-code）。
  - 错误时 --json 会向 stderr 输出 {{\"ok\":false,\"error\":{{\"code\":…,\"message\":…}}}}。",
        AUDIT_FILE_NAME
    );
}

#[derive(Debug, Serialize)]
struct AgentStatusReport {
    enabled: bool,
    active: bool,
    scopes: Vec<String>,
    expires_at_unix_ms: Option<u64>,
    remaining_ms: Option<u64>,
    updated_at_unix_ms: Option<u64>,
    path: String,
    mcp_command: String,
    mcp_config: serde_json::Value,
}

fn agent_cmd(mut args: impl Iterator<Item = String>) -> Result<()> {
    match args.next().as_deref() {
        Some("status") => agent_status_cmd(args),
        Some("enable") => agent_enable_cmd(args),
        Some("disable") => agent_disable_cmd(args),
        Some("-h" | "--help") | None => {
            print_agent_help();
            Ok(())
        }
        Some(other) => bail!("未知 agent 命令：{other}（使用 meowctl agent --help 查看用法）"),
    }
}

fn agent_status_cmd(mut args: impl Iterator<Item = String>) -> Result<()> {
    let mut json_output = false;
    let mut path = AgentGrant::default_path();
    while let Some(argument) = args.next() {
        match argument.as_str() {
            "-h" | "--help" => {
                print_agent_help();
                return Ok(());
            }
            "--json" => json_output = true,
            "--path" => path = PathBuf::from(take_value(&mut args, "--path")?),
            other => bail!("未知参数：{other}"),
        }
    }

    let grant =
        AgentGrant::load(&path).with_context(|| format!("无法读取授权文件 {}", path.display()))?;
    let report = agent_status_report(&grant, &path);
    if json_output {
        println!("{}", serde_json::to_string_pretty(&report)?);
    } else {
        print_agent_status(&report);
    }
    Ok(())
}

fn agent_enable_cmd(mut args: impl Iterator<Item = String>) -> Result<()> {
    let mut json_output = false;
    let mut path = AgentGrant::default_path();
    let mut scopes_arg: Option<String> = None;
    let mut duration: Option<u64> = None;

    while let Some(argument) = args.next() {
        match argument.as_str() {
            "-h" | "--help" => {
                print_agent_help();
                return Ok(());
            }
            "--json" => json_output = true,
            "--path" => path = PathBuf::from(take_value(&mut args, "--path")?),
            "--scopes" => scopes_arg = Some(take_value(&mut args, "--scopes")?),
            "--duration" => {
                duration = Some(parse_duration_ms(&take_value(&mut args, "--duration")?)?);
            }
            other => bail!("未知参数：{other}"),
        }
    }

    let scopes = parse_agent_scopes(scopes_arg)?;
    let expires_at = duration.map(|duration| now_unix_ms().saturating_add(duration));
    let grant = AgentGrant::enable(scopes, expires_at);
    grant
        .save(&path)
        .with_context(|| format!("无法写入授权文件 {}", path.display()))?;

    let report = agent_status_report(&grant, &path);
    if json_output {
        println!("{}", serde_json::to_string_pretty(&report)?);
    } else {
        println!(
            "已开启 Agent 接入：{}（{}）",
            report.scopes.join(", "),
            format_remaining(report.remaining_ms.as_ref())
        );
        println!("授权文件 {}", report.path);
        println!("MCP 命令 {}", report.mcp_command);
    }
    Ok(())
}

fn agent_disable_cmd(mut args: impl Iterator<Item = String>) -> Result<()> {
    let mut json_output = false;
    let mut path = AgentGrant::default_path();
    while let Some(argument) = args.next() {
        match argument.as_str() {
            "-h" | "--help" => {
                print_agent_help();
                return Ok(());
            }
            "--json" => json_output = true,
            "--path" => path = PathBuf::from(take_value(&mut args, "--path")?),
            other => bail!("未知参数：{other}"),
        }
    }

    let mut grant =
        AgentGrant::load(&path).with_context(|| format!("无法读取授权文件 {}", path.display()))?;
    grant.disable();
    grant
        .save(&path)
        .with_context(|| format!("无法写入授权文件 {}", path.display()))?;

    let report = agent_status_report(&grant, &path);
    if json_output {
        println!("{}", serde_json::to_string_pretty(&report)?);
    } else {
        println!("已关闭 Agent 接入");
    }
    Ok(())
}

fn mcp_cmd(mut args: impl Iterator<Item = String>) -> Result<()> {
    let mut common = ProxyCommon::default();
    let mut grant_path = AgentGrant::default_path();
    while let Some(argument) = args.next() {
        if matches!(argument.as_str(), "-h" | "--help") {
            eprintln!(
                "用法: meowctl mcp [--api <url>] [--secret <s>] [--prefix <dir>] [--grant <file>]\n\nMCP stdio server，通常由 Agent 的 MCP 客户端启动；stdout 只输出协议消息。"
            );
            return Ok(());
        }
        if parse_common_flag(&argument, &mut args, &mut common)? {
            continue;
        }
        match argument.as_str() {
            "--grant" => grant_path = PathBuf::from(take_value(&mut args, "--grant")?),
            other => bail!("未知参数：{other}"),
        }
    }

    let (control, controller) = match proxy_context(&common) {
        Ok(value) => value,
        Err(error) => exit_proxy_error(false, &error),
    };
    let server = McpServer::new(control, controller, grant_path, common.secret_value());
    meow_service::mcp::run_stdio(std::io::stdin().lock(), std::io::stdout().lock(), server)
        .context("MCP stdio 运行失败")?;
    Ok(())
}

fn agent_status_report(grant: &AgentGrant, path: &Path) -> AgentStatusReport {
    let now = now_unix_ms();
    let (mcp_command, mcp_config) = mcp_config();
    AgentStatusReport {
        enabled: grant.enabled,
        active: grant.is_active_at(now),
        scopes: grant.scopes.clone(),
        expires_at_unix_ms: grant.expires_at_unix_ms,
        remaining_ms: grant.remaining_ms(now),
        updated_at_unix_ms: grant.updated_at_unix_ms,
        path: path.display().to_string(),
        mcp_command,
        mcp_config,
    }
}

fn mcp_config() -> (String, serde_json::Value) {
    let exe = std::env::current_exe()
        .map(|path| path.display().to_string())
        .unwrap_or_else(|_| "meowctl".to_string());
    (
        format!("{exe} mcp"),
        serde_json::json!({
            "mcpServers": {
                "meow": {
                    "command": exe,
                    "args": ["mcp"]
                }
            }
        }),
    )
}

fn print_agent_status(report: &AgentStatusReport) {
    let state = if report.active {
        "已开启"
    } else if report.enabled {
        "已过期"
    } else {
        "已关闭"
    };
    println!("Agent 接入  {state}");
    println!(
        "权限        {}",
        if report.scopes.is_empty() {
            "无".to_string()
        } else {
            report.scopes.join(", ")
        }
    );
    println!(
        "有效期      {}",
        format_remaining(report.remaining_ms.as_ref())
    );
    println!("授权文件    {}", report.path);
    println!("MCP 命令    {}", report.mcp_command);
    if !report.active {
        println!("启用        meowctl agent enable --scopes read,test,switch,rules");
    }
}

fn format_remaining(remaining: Option<&u64>) -> String {
    let Some(remaining) = remaining else {
        return "长期有效".to_string();
    };
    let seconds = remaining / 1000;
    let minutes = seconds / 60;
    let hours = minutes / 60;
    let days = hours / 24;
    if days > 0 {
        format!("剩余 {days} 天")
    } else if hours > 0 {
        format!("剩余 {hours} 小时")
    } else if minutes > 0 {
        format!("剩余 {minutes} 分钟")
    } else {
        format!("剩余 {seconds} 秒")
    }
}

fn parse_agent_scopes(value: Option<String>) -> Result<Vec<String>> {
    let scopes: Vec<AgentScope> = match value {
        None => AgentScope::ALL.to_vec(),
        Some(raw) if raw.trim().eq_ignore_ascii_case("all") => AgentScope::ALL.to_vec(),
        Some(raw) => {
            let mut scopes: Vec<AgentScope> = Vec::new();
            for part in raw.split(',') {
                if part.trim().is_empty() {
                    continue;
                }
                let scope = AgentScope::parse(part)
                    .with_context(|| format!("未知权限：{part}（可用 read,test,switch,rules）"))?;
                if !scopes.contains(&scope) {
                    scopes.push(scope);
                }
            }
            if scopes.is_empty() {
                bail!("--scopes 不能为空");
            }
            scopes
        }
    };
    Ok(scopes
        .into_iter()
        .map(|scope| scope.as_str().to_string())
        .collect())
}

fn parse_duration_ms(value: &str) -> Result<u64> {
    let value = value.trim();
    let (number, factor) = if let Some(number) = value.strip_suffix("ms") {
        (number, 1u64)
    } else if let Some(number) = value.strip_suffix('s') {
        (number, 1_000)
    } else if let Some(number) = value.strip_suffix('m') {
        (number, 60_000)
    } else if let Some(number) = value.strip_suffix('h') {
        (number, 3_600_000)
    } else if let Some(number) = value.strip_suffix('d') {
        (number, 86_400_000)
    } else {
        (value, 1_000)
    };

    let number: u64 = number
        .trim()
        .parse()
        .with_context(|| format!("--duration 不是有效时长：{value}"))?;
    if number == 0 {
        bail!("--duration 必须大于 0");
    }
    number.checked_mul(factor).context("--duration 过大")
}

fn print_agent_help() {
    println!(
        "meowctl agent — 控制本机 Agent 的 MCP 权限（无需 root）

用法:
  meowctl agent status [--json] [--path <file>]
  meowctl agent enable [--scopes read,test,switch,rules] [--duration 30m|1h|24h] [--json] [--path <file>]
  meowctl agent disable [--json] [--path <file>]
  meowctl mcp [--api <url>] [--secret <s>] [--prefix <dir>] [--grant <file>]

说明:
  - 授权文件默认为 ~/Library/Application Support/meow-desktop/{}。
  - MCP server 每次工具调用都会重新读取授权，关闭或过期立即生效。
  - 权限：read（状态/列表/审计）、test（组测速）、switch（切换节点）、rules（自定义直连规则）。
  - --duration 支持 s/m/h/d，缺省长期有效；--scopes 缺省为全部权限。
  - meowctl mcp 是给 MCP 客户端启动的 stdio server，stdout 只输出协议消息。
  - 直接用 meowctl proxy 是用户/脚本入口，不受此授权限制；MCP 路径受授权控制。",
        AGENT_CONFIG_FILE
    );
}

fn print_help() {
    println!(
        "meowctl — meow-desktop 的服务/配置工具

用法:
  meowctl build-config <src> <dst> [选项]
  meowctl validate --core <path> --run-dir <dir> --config <path>
  meowctl install --request <json> [--dry-run] [--prefix <dir>]
  meowctl uninstall [--purge] [--prefix <dir>]
  meowctl upgrade [--prefix <dir>] [--skip-launchctl]
  meowctl reconfigure --options <json> --run-dir <dir> --core <path>
  meowctl run --core <path> --run-dir <dir> --config <path>
  meowctl update --run-dir <dir> --core <path> [--api <url>]
  meowctl status [--json] [--external-url <url>]
  meowctl start | stop [--prefix <dir>]
  meowctl proxy status|list|test|switch|audit [选项]
  meowctl agent status|enable|disable [选项]
  meowctl mcp [--api <url>]     # MCP stdio server（由 Agent 启动）

install/uninstall/upgrade/reconfigure/start/stop 需要 root；
status、build-config、proxy、agent 和 mcp 不需要。"
    );
}

fn print_build_help() {
    println!(
        "用法: meowctl build-config <src> <dst> [选项]

选项:
  --options <json>           从 JSON 读取 ConfigOptions
  --direct-rule <rule>       追加 DIRECT 规则（可重复）
  --allow-missing-groups     缺少主组时跳过区域组注入
  --log-level <level>        内核日志级别（默认 warning）
  --mixed-port <port>        mixed-port（默认 7890）
  --api-port <port>          external-controller 端口（默认 9090）
  -h, --help                 查看帮助"
    );
}

fn print_validate_help() {
    println!(
        "用法: meowctl validate --core <path> --run-dir <dir> --config <path>

用 meow -t 校验生成的配置。run-dir 需要包含 Country.mmdb。"
    );
}

fn print_install_help() {
    println!(
        "用法: meowctl install --request <json> [--dry-run] [--prefix <dir>]

request JSON:
  {{\"subscription_url\": \"https://...\", \"direct_rules\": []}}

通常由 App 通过管理员授权调用；--dry-run 只校验并打印计划。"
    );
}
