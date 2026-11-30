# 喵～ 开发与高级用法

> 普通用户请看 [README](../README.md)。这里只保留开发概览；实现细节、测试约定和易踩坑以代码和 [CLAUDE.md](../CLAUDE.md) 为准。

macOS 代理客户端，封装 [meow-rs](https://github.com/meow-rs/meow-rs) 内核，可以理解为 macOS 上的 Clash Verge 同类产品。界面用 Rust + GPUI，仅支持 macOS 13 及以上。

界面截图：[主界面](screenshot.png) · [自动组](screenshot-auto.png)

## 环境与构建

需要 macOS 13+、完整 Xcode 15.2+（GPUI 需要 `xcrun metal`，只有 Command Line Tools 不够）和 Rust 1.100.1（`rust-toolchain.toml` 已固定）。内核与 `Country.mmdb` 通过 `MIAO_CORE_DIR` 或 `vendor/core/` 提供；打包后的 App 自带这些资源。

```bash
make dev-core      # 准备 target/dev-core
cargo run          # 打开应用
cargo run -- --check
make check         # cargo check --workspace --all-targets
make test
make fmt
make clippy
make snapshot      # GPUI 离屏截图
make bundle        # 生成 dist/Miao.app
```

首次构建要编译 GPUI，可能需要十几分钟；`make dev-core` 不会联网下载。

## 代码结构

```text
crates/
├── miao-core/     # API、模型、额度解析、选择策略、纯状态机（无 GPUI）
├── miao-service/  # 配置、安装/服务、订阅、规则、Agent 授权、MCP、miaoctl（无 GPUI）
└── miao-app/      # GPUI 界面、主题、轮询与任务编排
```

依赖方向是 `miao-app → miao-service → miao-core`。业务规则放在前两层，UI 只负责渲染；切换策略、规则处理等不要在 UI、CLI、MCP 里重复实现。

## 运行与发布

默认是托管模式：App 通过管理员授权安装 root LaunchDaemon，读取内核的本地 REST API（默认 `127.0.0.1:9090`）。开发时可用 `--api-url` / `--secret` 或 `MIAO_API_URL` / `MIAO_API_SECRET` 连接外部内核。

打包脚本把 `meow`、`Country.mmdb`、`miaoctl` 放进 `Miao.app`。

## 命令行与 MCP

`miaoctl` 负责安装、升级、订阅和控制；`proxy`、`agent`、`mcp` 子命令不需要 root。完整参数以 `miaoctl --help` 和 `miaoctl proxy --help` 为准。

MCP 通过 stdio 提供 `proxy_*` 和 `rules_*` 工具，权限由设置窗口的“Agent 接入”控制，授权和审计文件在 `~/Library/Application Support/miao/`。工具定义见 `crates/miao-service/src/mcp.rs`。

## 约定

- 自动组只读；订阅信息伪节点必须过滤；切换策略统一走 `miao_core::selection`。
- 不展示连接目标或浏览历史；不渲染 emoji 国旗；额度按订阅刷新快照展示。
- 更多实现细节和易踩坑见 [CLAUDE.md](../CLAUDE.md)。

## 限制

- 当前为 ad-hoc 签名，公开分发前需要 Developer ID、公证和 arm64 core。
- 额度来自订阅信息节点，最多滞后一个订阅更新周期。

## License

MIT
