//! Command line entry point for the managed-core tooling.
//!
//! P0 only ships `build-config` and `validate`; install/run/update/status are
//! added in P1 alongside the LaunchDaemon installer.

use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context as _, Result, bail};
use meow_service::{ConfigOptions, build_config};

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

    validate_config(&core, &run_dir, &config)
}

fn validate_config(core: &Path, run_dir: &Path, config: &Path) -> Result<()> {
    let output = Command::new(core)
        .arg("-t")
        .arg("-d")
        .arg(run_dir)
        .arg("-f")
        .arg(config)
        .output()
        .with_context(|| format!("无法执行内核：{}", core.display()))?;

    if output.status.success() {
        println!("配置校验通过：{}", config.display());
        return Ok(());
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    eprint!("{stdout}{stderr}");
    bail!("配置校验失败（退出码 {:?}）", output.status.code())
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

选项:
  -h, --help    查看帮助

build-config 和 validate 的详细选项见各自的 --help。"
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
