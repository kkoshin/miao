# meow desktop

`meow desktop` 是 macOS 上的代理客户端：用 Rust + [GPUI](https://github.com/zed-industries/zed/tree/main/crates/gpui) 写成，界面组件复用 [longbridge/gpui-kit](https://github.com/longbridge/gpui-kit)，配色和排版尽量贴近 Zed 的 One Dark。它自带 meow 内核和订阅更新，**首次打开只需要一个订阅地址**：点“开启代理”后默认以 TUN 接管系统流量，之后可以切换节点、查看延迟和额度。

不需要预先安装其他代理软件、内核或命令行工具。

![meow desktop 截图](docs/screenshot.png)

自动组界面（只读，展示内核当前选择）：

![自动组](docs/screenshot-auto.png)

## 功能

- 首次打开输入订阅地址，点“开启代理”即可；默认 TUN，无需额外安装。
- 浏览所有代理组和节点，按区域自动组、分流规则分组展示。
- 在 Selector 组（默认 `节点选择`）里手动切换节点或区域自动组；切换后立即刷新界面。
- 展示订阅额度：剩余流量、套餐到期时间（来自订阅中的 `剩余流量：…` / `套餐到期：…` 信息节点）。
- 展示当前出口链路：`节点选择 → 台湾-自动 → 台湾-IEPL 03`，并递归解析嵌套组。
- 节点搜索、实时延迟、组内延迟测试（仅 Selector 组）。
- 展示本次运行的下行/上行实时速率与会话总量（来自 `/connections`）。
- 提供无需 root 的 `meowctl proxy` 命令行，脚本或 Agent 可查询、测速和切换节点。
- 设置页提供 Agent 接入授权；本机 Agent 可通过 MCP 查询、测速和切换节点。
- 连接中断时保留上次快照并显示离线横幅，自动重连。
- 内置 Zed 风格的暗色主题；支持通过 MCP 管理自定义 DIRECT 规则、更新/更换订阅、关闭代理。

自动组（URLTest/Fallback/LoadBalance）由 meow 内核负责选路，界面按只读处理：查看它们的当前节点和延迟，但不会在组内手动固定节点。这样可以避免“组测速清除 URLTest 手动固定”的副作用，也不会在不知情的情况下改变自动选路。

## 快速开始

### 直接使用 .app

```bash
./scripts/package-macos.sh
open dist/meow-desktop.app
```

首次打开：

1. 粘贴订阅地址。
2. 点“开启代理”，输入一次 Mac 管理员密码。
3. 代理默认以 TUN 接管系统流量；之后直接在界面里切换节点。

订阅每 24 小时自动更新。齿轮设置里可以更新/更换订阅、更新版本、打开日志或关闭代理；自定义 DIRECT 规则通过 Agent 接入（MCP）管理。

要求 macOS 13+ 和完整 Xcode 15.2+（GPUI 构建需要 `xcrun metal`，仅安装 Command Line Tools 不够）；Rust 工具链已在 `rust-toolchain.toml` 固定为 `1.100.1`。

### 从源码运行

```bash
make dev-core   # 准备 meow/Country.mmdb 到 target/dev-core
cargo run
```

`make dev-core` 优先从 `MEOW_CORE_DIR` 或 `vendor/core/` 取 core；打包后的 App 自带 core，不依赖这些目录。

首次构建会编译 GPUI 依赖，Intel Mac 上大约需要 10–20 分钟；之后是增量构建。

只检查状态、不打开窗口：

```bash
cargo run -- --check
```

```text
连接     代理
服务     代理已开启 · v0.30.0
API      http://127.0.0.1:9090
运行目录 /Library/Application Support/meow-desktop
TUN      已启用
订阅     2026-11-29 21:00（成功 · 无变化）
版本     v0.30.0
内核模式 rule
代理组   13
节点     107（已过滤订阅信息节点）
剩余流量 4.5 GB
套餐到期 长期有效
当前出口 节点选择 -> 台湾-自动 -> 🇹🇼|台湾-IEPL 03
本次流量 ↓ 638 MB  ↑ 680 MB
```

### 选项

```text
--api-url <URL>   仅开发/调试：连接外部 meow API
--secret <SECRET> 仅开发/调试：外部 API Bearer token
--check           只读取并打印状态，不打开窗口
-h, --help        帮助
```

环境变量 `MEOW_API_URL`、`MEOW_API_SECRET` 仅用于开发/调试。日志级别可用 `RUST_LOG` 调整，默认 `warn,meow_desktop=info`。

### 用脚本或 Agent 操作

`meowctl proxy` 提供不需要 root 的查询/切换入口，App 不需要保持打开（代理本身是 LaunchDaemon）：

```bash
meowctl proxy status --json
meowctl proxy list
meowctl proxy list --group 节点选择
meowctl proxy list --group 节点选择 --region TW
meowctl proxy test --group 节点选择
meowctl proxy switch --region TW --fastest --dry-run --json
meowctl proxy switch --region TW --fastest
meowctl proxy audit --tail 20
```

- 只允许在 Selector（手动选择）组中切换；自动组保持只读，避免破坏 URLTest/Fallback 的自动选路。
- `--region` 接受 `HK` / `TW` / `US` 等代码，也接受 `香港` / `台湾` / `taiwan` 等名称；匹配到多个节点时需要加 `--fastest`（选延迟最低），或用 `--node` 精确指定。
- 切换成功后会重新读取快照验证出口链路；`--dry-run` 只解析并展示计划，不会调用切换接口。
- `--json` 输出结构化结果；错误写入 stderr，退出码 `2` 表示参数/策略拒绝，`3` 表示 API 不可达。
- 两次实际变更之间默认冷却 2 秒，防止 agent 反复抖动；`--force` 可跳过。
- 审计追加到 `~/Library/Application Support/meow-desktop/agent-audit.jsonl`；`MEOW_AGENT` 环境变量可作为调用方名称，例如 `MEOW_AGENT=claude-code meowctl proxy switch ...`。
- 控制规则位于 `meow-service::proxy`；MCP 和设置页复用同一层，避免和 UI 的只读边界漂移。

> 安装后的 `meowctl` 位于 `/Library/Application Support/meow-desktop/bin/meowctl`（无需 root 即可执行）；源码环境可用 `cargo run -p meow-service --bin meowctl --`。

> 直接对 `127.0.0.1:9090` 调 API 仍然可以绕过这些规则。这里提供的是受支持的稳定接口、安全默认值和审计，不是防同用户进程的沙箱。

### Agent 接入（MCP）

设置 → Agent 接入 可以授权本机 Agent 通过 MCP 操作代理：

- 顶部开关控制是否允许 Agent 接入；关闭立即撤销，Agent 下一次调用就会被拒绝。
- 权限勾选：`读取状态`（状态/组列表/审计）、`延迟测试`（Selector 组测速）、`切换节点`（Selector 组内切换）、`自定义规则`（添加/删除 DIRECT 规则并应用）。
- 有效期：`长期有效`，或`限时自动关闭`（1 小时；更长时长可用 `meowctl agent enable --duration` 设置）。
- 授权变更立即生效，无需重启 App 或 MCP server。

点“复制 MCP 配置”会得到：

```json
{
  "mcpServers": {
    "meow": {
      "command": "/Library/Application Support/meow-desktop/bin/meowctl",
      "args": ["mcp"]
    }
  }
}
```

把它加入 Claude Desktop / Cursor 的 MCP 配置，或让 Claude Code 用同样的 command/args 启动 `meow`。MCP server 通过 stdio 通信，不监听端口；App 不需要保持打开（代理本身是 LaunchDaemon）。配置使用安装目录下的稳定路径，App 移动或升级不受影响。

MCP 工具：`proxy_status`、`proxy_list`、`proxy_test`、`proxy_switch`、`proxy_audit`、`rules_list`、`rules_add`、`rules_remove`、`rules_apply`。授权文件位于 `~/Library/Application Support/meow-desktop/agent.json`，每次工具调用都会重新读取，也可以从命令行管理：

```bash
meowctl agent status
meowctl agent enable --scopes read,test,switch,rules
meowctl agent enable --scopes read,test,switch,rules --duration 1h
meowctl agent disable
```

自定义 DIRECT 规则不再出现在设置页，而由 Agent 用结构化参数管理：

```json
rules_add    { "target": "example.com", "match": "suffix" }
rules_add    { "target": "10.0.0.0/8", "match": "cidr", "apply": true }
rules_remove { "index": 1, "apply": true }
rules_apply
```

- `match`：`suffix`（默认，域名及子域名）、`exact`、`keyword`、`cidr`；`cidr` 接受 `10.0.0.0/8`，裸 IP 会自动补 `/32` 或 `/128`。
- 添加/删除默认只保存；`apply=true` 或 `rules_apply` 会重建配置并热加载，可能弹出 macOS 管理员授权。
- 应用失败时规则仍会保存，结果里带 `warning` 和 `needs_apply`，可以稍后重试 `rules_apply`。

> MCP 路径受授权控制；直接运行 `meowctl proxy` 是用户/脚本入口，不受此授权限制，但同样写入审计。授权文件由用户账户持有，因此这是安全默认值和可追溯性，不是防同用户进程的沙箱。

### 设置

齿轮按钮里可以：

- 查看代理状态、内核版本和上次订阅更新时间
- 重启后台服务、更新内核、打开日志目录
- 查看当前订阅地址，立即更新订阅或更换订阅
- 授权本机 Agent 通过 MCP 查询/切换节点、管理自定义直连规则
- 关闭代理（主窗口连接状态菜单中）

订阅地址会在通过 App 安装或更换时记到用户私有的 `settings.json`（0600），用于设置页展示；内核更新仍只读取系统目录里 root 所有的 `subscription-url.txt`。旧版本安装第一次打开设置时，如果系统文件对当前用户不可读，点一次“读取地址”并授权即可导入，之后直接显示。

端口、系统代理/TUN 开关暂时没有 UI。

## 项目结构

```text
meow-desktop/
├── Cargo.toml                  # 三 crate workspace，默认构建桌面端
├── rust-toolchain.toml         # 1.100.1
├── assets/icons/AppIcon.icns  # macOS 应用图标（打包时写入 Contents/Resources）
├── assets/themes/meow-zed.json # 内嵌的 Zed One Dark 主题
├── docs/screenshot.png         # 离屏渲染生成的截图
├── packaging/Info.plist
├── scripts/package-macos.sh
├── scripts/fetch-core.sh       # 准备 target/dev-core
├── scripts/vendor-core.sh      # 保存构建用 core/mmdb 到 vendor/core
└── crates/
    ├── meow-core/              # 无 GPUI 依赖：API、模型、额度解析、纯状态机
    │   ├── src/{api,error,model,quota,state}.rs
    │   └── tests/api.rs        # tiny_http 模拟 meow API
    ├── meow-service/           # 无 GPUI 依赖：配置生成、服务检测、安装、订阅与代理控制
    │   ├── src/config.rs       # build-config.rb 的 Rust 移植
    │   ├── src/{installer,service,subscription,paths,settings,authorize,launcher}.rs
    │   ├── src/proxy.rs        # Agent/CLI 控制层：解析、切换、验证、审计
    │   ├── src/rules.rs        # 自定义直连规则：生成、校验、保存、root 应用
    │   ├── src/agent.rs        # Agent 授权文件、范围与过期
    │   ├── src/mcp.rs          # MCP stdio server（JSON-RPC）
    │   ├── src/bin/meowctl.rs  # install/upgrade/reconfigure/run/update/status/proxy/agent/mcp
    │   └── tests/fixtures/     # 脱敏订阅与 Ruby 参考输出
    └── meow-desktop/           # lib + bin：UI、主题、任务、CLI
        ├── src/main.rs         # 引导、CLI、--check
        ├── src/app.rs          # MeowApp Entity、顺序轮询、切换/测速任务
        ├── src/theme.rs
        ├── src/format.rs
        └── src/ui/             # TitleBar、Sidebar、Header、List、StatusBar、Settings
```

`meow-service` 负责配置生成、安装、订阅更新和服务状态；桌面只通过本地 REST API 读取内核数据。

### 数据流

```text
meow core (内置 root LaunchDaemon, 127.0.0.1:9090)
      │ GET /proxies /version /configs /connections
      ▼
meow-core::MeowClient          ← 同步 ureq，只在 GPUI 后台线程调用
      │ Snapshot / ApiError
      ▼
MeowApp::apply_fetch
      │ 纯 reducer：Model::apply_snapshot
      ▼
NodeListDelegate  ← sync_list
      │
      ▼
GPUI render → ui/* → gpui-kit 组件
```

- **轮询是顺序的**：一次快照请求（`/proxies`、`/version`、`/configs`、`/connections`）完成后才等待 3 秒；手动刷新/切换会通过 `smol::channel` 唤醒下一次请求，避免请求重叠。
- **HTTP 只在后台线程执行**：`meow-core` 用同步 `ureq`，由 `cx.background_spawn` 承接；不引入 tokio，也不会阻塞 UI 线程。
- **切换节点**：PUT `/proxies/{group}` → 成功后先乐观更新 `now`，再立即请求一次快照，最后恢复轮询。
- **额度**：从 `/proxies` 中带 `剩余流量` / `套餐到期` 等关键词的伪节点解析；这类节点会从所有组、搜索结果和切换请求中过滤。订阅更新脚本不保存 `subscription-userinfo`，因此额度是订阅刷新时的快照，不是本地实时统计。应用不会读取或请求订阅 URL。
- **延迟**：直接展示 `/proxies` 里的 `history`；手动组测速调用 `/group/{group}/delay`。组测速只对 Selector 开放，避免清除 URLTest 的手动固定状态；meow 0.30 的组测速只返回成功节点，未返回的成员会保留原有延迟，而不是被误判为超时。

## 设计说明

- 界面使用渐进的 Zed 三层表面：`#3b414d` title/status bar、`#2f343e` sidebar/panel、`#282c33` 内容画布；边框 `#363c46`，强调色 `#74ade8`。
- 节点名前的 emoji 旗帜在部分字体回退链里会变成豆腐块，因此列表和链路使用 `HK` / `TW` / `JP` 等区域徽标，显示名去掉旗帜前缀。
- 节点列表、按钮、输入框、通知、标题栏等来自 gpui-kit；侧边栏组导航为应用自定义行（便于展示额度和分组），视觉 token 与 gpui-kit 共用。主题由 `ThemeRegistry` 内嵌加载，解析失败时回退到默认暗色主题。
- 自动组只读；Selector 组可写。切换前会校验节点确实属于当前组，并拒绝订阅信息伪节点。
- 未启动或尚未拿到代理数据时，主窗口只保留状态和开启入口；连接胶囊、内核版本和底部状态栏等有数据后再出现。

## 测试

```bash
cargo test -p meow-core              # 额度解析、状态机、mock HTTP 集成测试
cargo test -p meow-service           # 配置生成 golden / Ruby 参考对照
cargo test -p meow-service --test proxy  # 控制层：切换、验证、冷却与审计
cargo test -p meow-service --test mcp    # MCP 协议、权限与工具分发
cargo test -p meow-service rules          # 直连规则生成、校验与描述
cargo test -p meow-desktop --lib     # 区域标签、主题解析
cargo check
cargo clippy --workspace --all-targets -- -D warnings
```

配置生成可以先离线检查：

```bash
cargo run -p meow-service --bin meowctl -- \
  build-config <subscription.yaml> /tmp/config.yaml
cargo run -p meow-service --bin meowctl -- \
  validate --core target/dev-core/meow --run-dir target/dev-core --config /tmp/config.yaml
```

### 离屏截图

不依赖 macOS 屏幕录制权限，直接用 GPUI 的 Metal headless renderer 渲染真实界面：

```bash
cargo run -p meow-desktop --features snapshot --example snapshot \
  -- http://127.0.0.1:9090 /tmp/meow.png

# 设置窗口（用示例订阅地址预览）
cargo run -p meow-desktop --features snapshot --example snapshot \
  -- http://127.0.0.1:9090 /tmp/meow-settings.png settings

# 未启动状态
cargo run -p meow-desktop --features snapshot --example snapshot \
  -- http://127.0.0.1:9090 /tmp/meow-stopped.png stopped
```

## 已知限制

- 只在 macOS 13.7 x86_64 + Xcode 15.2 + Rust 1.100.1 上实际构建、链接、渲染验证；gpui-kit 上游文档的基线更高，因此版本被精确固定（`gpui-kit = "=0.11.0"`，其依赖 `gpui-pre = 0.3.14`）。升级前请先跑一遍离屏截图和 `--check`。
- 代理默认使用 9090/7890；开启前会检查端口，被其他程序占用时会给出提示。
- 设置支持查看当前订阅地址、更新/更换订阅、重启服务、版本更新和日志；自定义 DIRECT 规则改由 MCP 管理；端口、系统代理和 TUN 开关尚未提供 UI。
- `meowctl` 和服务目前是 ad-hoc 签名；公开分发前需要 Developer ID、公证，以及 Apple Silicon 的 arm64 core。
- 构建 staging 使用 `MEOW_CORE_DIR` 或 `vendor/core/`；公开发布前应改为从固定版本的 meow-rs 发布包/源码获取并校验。
- 额度来自订阅信息节点，可能最多滞后一个订阅更新周期（本机为每天一次）；没有 total/已用字段时不会伪造进度条。无法解析的额度文本（例如“不限”）会原样显示。
- 订阅使用内联节点。若未来配置 `proxy-providers`，provider 成员会以无延迟的占位行保留并可切换；provider 的 `subscriptionInfo` 额度暂未接入，额度仍以订阅信息节点为准。
- 自动组不提供手动固定/恢复自动按钮；这是有意的只读边界。
- Agent 接入通过 `meowctl mcp` 提供 stdio MCP server；设置页提供授权、复制配置和审计摘要。尚未实现向 Claude Code / Claude Desktop / Cursor 配置的一键写入。
- 键盘：`Tab` 可聚焦节点列表，`↑`/`↓` 选择，`Enter` 切换；代理组侧边栏目前以鼠标点击为主。
- 不展示 `/connections` 的目标地址、`/traffic/ledger` 的浏览记录或 `/api/subscriptions` 的订阅 URL。
- `docs/screenshot*.png` 来自本机实际订阅（含额度与节点名）；公开分享前可按需替换为脱敏截图。

## License

MIT
