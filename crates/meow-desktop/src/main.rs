use std::sync::Arc;

use anyhow::{Context as _, Result};
use gpui_kit::component::TitleBar;
use gpui_kit::*;
use meow_core::{Expiry, MeowClient, format_bytes};
use meow_desktop::theme;
use meow_desktop::{AppBootstrap, MeowApp};
use meow_service::{
    AppSettings, ConnectionMode, ServiceController, ServiceState, SubscriptionStatus, tun_present,
};
use tracing_subscriber::EnvFilter;

gpui_kit::actions!(meow_desktop, [Quit]);

const DEFAULT_API_URL: &str = "http://127.0.0.1:9090";

fn main() {
    init_tracing();

    if let Err(error) = run() {
        eprintln!("meow-desktop: {error:#}");
        std::process::exit(1);
    }
}

fn run() -> Result<()> {
    let cli = Cli::parse(std::env::args().skip(1))?;
    if cli.check {
        return run_check(&cli);
    }

    let settings = AppSettings::load();
    let service = ServiceController::system();
    let bootstrap = build_bootstrap(&cli, settings, service)?;

    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .run(move |cx| {
            gpui_kit::init(cx);
            theme::install(cx);
            cx.set_quit_mode(QuitMode::LastWindowClosed);

            cx.bind_keys([
                #[cfg(target_os = "macos")]
                KeyBinding::new("cmd-q", Quit, None),
                #[cfg(not(target_os = "macos"))]
                KeyBinding::new("alt-f4", Quit, None),
            ]);
            cx.on_action(|_: &Quit, cx: &mut App| cx.quit());

            let options = WindowOptions {
                window_bounds: Some(WindowBounds::centered(None, size(px(1080.), px(720.)), cx)),
                window_min_size: Some(size(px(900.), px(600.))),
                app_id: Some("meow-desktop".into()),
                ..TitleBar::window_options()
            };

            let result = gpui_kit::open_window(options, cx, move |window, cx| {
                window.set_window_title("meow desktop");
                window.activate_window();
                cx.new(|cx| MeowApp::with_bootstrap(window, cx, bootstrap, None))
            });
            if let Err(error) = result {
                eprintln!("meow-desktop: 无法创建窗口：{error:#}");
                std::process::exit(1);
            }

            cx.activate(true);
        });

    Ok(())
}

fn build_bootstrap(
    cli: &Cli,
    settings: AppSettings,
    service: ServiceController,
) -> Result<AppBootstrap> {
    let mode = if cli.api_url.is_some() {
        ConnectionMode::External
    } else {
        ConnectionMode::Managed
    };
    let external_url = cli
        .api_url
        .clone()
        .unwrap_or_else(|| DEFAULT_API_URL.to_string());
    let secret = if mode == ConnectionMode::External {
        cli.secret.clone()
    } else {
        None
    };

    let url = match mode {
        ConnectionMode::Managed => service.managed_api_url(),
        ConnectionMode::External => external_url.clone(),
    };

    let client = Arc::new(
        MeowClient::new(url)
            .with_context(|| "无法创建 meow API 客户端")?
            .with_secret(secret.clone()),
    );

    Ok(AppBootstrap {
        client,
        settings,
        service,
        mode,
        external_url,
        external_secret: secret,
    })
}

fn init_tracing() {
    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new("warn,meow_desktop=info"));
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_target(false)
        .try_init();
}

struct Cli {
    api_url: Option<String>,
    secret: Option<String>,
    check: bool,
}

impl Cli {
    fn parse(mut args: impl Iterator<Item = String>) -> Result<Self> {
        let mut api_url = std::env::var("MEOW_API_URL")
            .ok()
            .filter(|value| !value.trim().is_empty());
        let mut secret = std::env::var("MEOW_API_SECRET")
            .ok()
            .filter(|value| !value.is_empty());
        let mut check = false;

        while let Some(argument) = args.next() {
            match argument.as_str() {
                "-h" | "--help" => {
                    print_help();
                    std::process::exit(0);
                }
                "--check" => check = true,
                "--api-url" => {
                    api_url = Some(
                        args.next()
                            .context("--api-url 需要一个值，例如 http://127.0.0.1:9090")?,
                    );
                }
                "--secret" => {
                    secret = Some(args.next().context("--secret 需要一个值")?);
                }
                _ if argument.starts_with("--api-url=") => {
                    api_url = Some(argument["--api-url=".len()..].to_string());
                }
                _ if argument.starts_with("--secret=") => {
                    secret = Some(argument["--secret=".len()..].to_string());
                }
                other => anyhow::bail!("未知参数：{other}。使用 --help 查看用法。"),
            }
        }

        if api_url
            .as_deref()
            .is_some_and(|value| value.trim().is_empty())
        {
            anyhow::bail!("API 地址不能为空");
        }

        Ok(Self {
            api_url,
            secret,
            check,
        })
    }
}

/// Headless diagnostics: fetch the same snapshot the window uses and print a
/// compact summary. No window server required.
fn run_check(cli: &Cli) -> Result<()> {
    let settings = AppSettings::load();
    let service = ServiceController::system();
    let bootstrap = build_bootstrap(cli, settings, service)?;

    let external = if bootstrap.mode == ConnectionMode::External {
        Some((
            bootstrap.external_url.as_str(),
            bootstrap.external_secret.as_deref(),
        ))
    } else {
        None
    };
    let state = bootstrap.service.status(external);

    println!("连接     {}", mode_label(bootstrap.mode));
    println!("服务     {}", describe_state(&state));
    println!("API      {}", bootstrap.client.base_url());
    println!("运行目录 {}", bootstrap.service.paths.root.display());
    println!(
        "TUN      {}",
        if tun_present() {
            "已启用"
        } else {
            "未启用"
        }
    );
    match SubscriptionStatus::read(&bootstrap.service.paths.last_update_path()) {
        Some(update) => {
            let text = if let Some(error) = update.error {
                format!("失败：{error}")
            } else if update.changed {
                "成功（配置有更新）".to_string()
            } else {
                "成功（配置无变化）".to_string()
            };
            let checked = if update.checked_at_unix == 0 {
                "—".to_string()
            } else {
                chrono::DateTime::<chrono::Local>::from(
                    std::time::UNIX_EPOCH + std::time::Duration::from_secs(update.checked_at_unix),
                )
                .format("%Y-%m-%d %H:%M")
                .to_string()
            };
            println!("订阅     {checked}（{text}）");
        }
        None => println!("订阅     尚无更新记录"),
    }

    let snapshot = bootstrap
        .client
        .fetch_snapshot()
        .with_context(|| format!("无法从 {} 读取 meow API", bootstrap.client.base_url()))?;

    println!("版本     {}", snapshot.version.as_deref().unwrap_or("未知"));
    println!("内核模式 {}", snapshot.mode.as_deref().unwrap_or("未知"));

    let groups = snapshot.groups().count();
    let nodes = snapshot
        .proxies
        .values()
        .filter(|proxy| !proxy.is_group())
        .count();
    println!("代理组   {groups}");
    println!("节点     {nodes}（已过滤订阅信息节点）");

    if let Some(quota) = snapshot.quota.as_ref() {
        if let Some(remaining) = quota.remaining.as_ref() {
            println!("剩余流量 {remaining}");
        } else if let Some(raw) = quota.remaining_raw.as_deref() {
            println!("剩余流量 {raw}");
        }
        if let Some(expiry) = quota.expiry.as_ref() {
            let text = match expiry {
                Expiry::LongTerm => "长期有效".to_string(),
                Expiry::Date(date) => date.normalized.clone(),
                Expiry::Other(value) => value.clone(),
            };
            println!("套餐到期 {text}");
        }
    } else {
        println!("额度     订阅未提供");
    }

    if !snapshot.primary_chain().is_empty() {
        println!("当前出口 {}", snapshot.primary_chain().join(" -> "));
    }

    if let Ok(totals) = bootstrap.client.connections_totals() {
        println!(
            "本次流量 ↓ {}  ↑ {}",
            format_bytes(totals.download),
            format_bytes(totals.upload)
        );
    }

    Ok(())
}

fn mode_label(mode: ConnectionMode) -> &'static str {
    match mode {
        ConnectionMode::Managed => "代理",
        ConnectionMode::External => "外部",
    }
}

fn describe_state(state: &ServiceState) -> String {
    match state {
        ServiceState::Checking => "检查中".to_string(),
        ServiceState::External { url, version } => format!(
            "外部服务 {url}{}",
            version
                .as_deref()
                .map(|version| format!(" · {version}"))
                .unwrap_or_default()
        ),
        ServiceState::ManagedRunning { version, .. } => format!(
            "代理已开启{}",
            version
                .as_deref()
                .map(|version| format!(" · {version}"))
                .unwrap_or_default()
        ),
        ServiceState::ManagedStopped { .. } => "代理未开启".to_string(),
        ServiceState::NotInstalled => "未开启".to_string(),
        ServiceState::Failed { message } => format!("失败：{message}"),
    }
}

fn print_help() {
    println!(
        "meow desktop — macOS 代理客户端

用法:
  meow-desktop [选项]

选项:
  --api-url <URL>   仅开发/调试：连接外部 meow API（默认 {DEFAULT_API_URL}）
  --secret <SECRET> 仅开发/调试：外部 API Bearer token
  --check           只读取并打印状态，不打开窗口
  -h, --help        显示帮助

环境变量:
  MEOW_API_URL      同 --api-url（仅开发/调试）
  MEOW_API_SECRET   同 --secret（仅开发/调试）
  RUST_LOG          日志过滤 (默认 warn,meow_desktop=info)"
    );
}
