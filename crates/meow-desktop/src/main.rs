use std::sync::Arc;

use anyhow::{Context as _, Result};
use gpui_kit::component::TitleBar;
use gpui_kit::*;
use meow_core::{Expiry, MeowClient, format_bytes};
use meow_desktop::MeowApp;
use meow_desktop::theme;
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
    let client = Arc::new(
        MeowClient::new(cli.api_url)
            .with_context(|| "无法创建 meow API 客户端")?
            .with_secret(cli.secret),
    );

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

            let client = client.clone();
            let result = gpui_kit::open_window(options, cx, move |window, cx| {
                window.set_window_title("meow desktop");
                window.activate_window();
                cx.new(|cx| MeowApp::new(window, cx, client.clone(), None))
            });
            if let Err(error) = result {
                eprintln!("meow-desktop: 无法创建窗口：{error:#}");
                std::process::exit(1);
            }

            cx.activate(true);
        });

    Ok(())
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
    api_url: String,
    secret: Option<String>,
    check: bool,
}

impl Cli {
    fn parse(mut args: impl Iterator<Item = String>) -> Result<Self> {
        let mut api_url = std::env::var("MEOW_API_URL")
            .ok()
            .filter(|value| !value.trim().is_empty())
            .unwrap_or_else(|| DEFAULT_API_URL.to_string());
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
                    api_url = args
                        .next()
                        .context("--api-url 需要一个值，例如 http://127.0.0.1:9090")?;
                }
                "--secret" => {
                    secret = Some(args.next().context("--secret 需要一个值")?);
                }
                _ if argument.starts_with("--api-url=") => {
                    api_url = argument["--api-url=".len()..].to_string();
                }
                _ if argument.starts_with("--secret=") => {
                    secret = Some(argument["--secret=".len()..].to_string());
                }
                other => anyhow::bail!("未知参数：{other}。使用 --help 查看用法。"),
            }
        }

        if api_url.trim().is_empty() {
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
    let client = MeowClient::new(cli.api_url.clone())
        .with_context(|| "无法创建 meow API 客户端")?
        .with_secret(cli.secret.clone());
    let snapshot = client
        .fetch_snapshot()
        .with_context(|| format!("无法从 {} 读取 meow API", cli.api_url))?;

    println!("API      {}", cli.api_url);
    println!("版本     {}", snapshot.version.as_deref().unwrap_or("未知"));
    println!("模式     {}", snapshot.mode.as_deref().unwrap_or("未知"));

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

    if let Ok(totals) = client.connections_totals() {
        println!(
            "本次流量 ↓ {}  ↑ {}",
            format_bytes(totals.download),
            format_bytes(totals.upload)
        );
    }

    Ok(())
}

fn print_help() {
    println!(
        "meow desktop — meow-headless 的桌面查看器

用法:
  meow-desktop [选项]

选项:
  --api-url <URL>   meow API 地址 (默认 {DEFAULT_API_URL})
  --secret <SECRET> 可选的 API Bearer token
  --check           只读取并打印状态，不打开窗口
  -h, --help        显示帮助

环境变量:
  MEOW_API_URL      同 --api-url
  MEOW_API_SECRET   同 --secret
  RUST_LOG          日志过滤 (默认 warn,meow_desktop=info)"
    );
}
