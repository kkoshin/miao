//! Command line entry point for the managed-core tooling.

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use meow_service::{
    BundlePaths, ConfigOptions, InstallRequest, ServiceController, ServicePaths,
    SubscriptionStatus, build_config, install, reconfigure, run_core, start, stop, tun_present,
    uninstall, update_subscription, upgrade,
};
use serde::Serialize;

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
        ServiceState::OldHeadlessInstalled => "检测到旧 meow-headless".to_string(),
        ServiceState::Failed { message } => format!("失败：{message}"),
    }
}

fn parse_port(value: String, flag: &str) -> Result<u16> {
    value
        .parse::<u16>()
        .with_context(|| format!("{flag} 不是有效端口：{value}"))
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

install/uninstall/upgrade/reconfigure/start/stop 需要 root；status 和 build-config 不需要。"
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
  {{\"subscription_url\": \"https://...\", \"direct_rules\": [], \"takeover_headless\": false}}

通常由 App 通过管理员授权调用；--dry-run 只校验并打印计划。"
    );
}
