# meow desktop

`meow desktop` 是 [meow-headless](../meow-headless) 的桌面查看器：用 Rust + [GPUI](https://github.com/zed-industries/zed/tree/main/crates/gpui) 写成，界面组件复用 [longbridge/gpui-kit](https://github.com/longbridge/gpui-kit)，配色和排版尽量贴近 Zed 的 One Dark。

默认通过 meow-headless 的本地 REST API 通信，不修改旧 meow-headless 的文件。P1 增加了可选的内置内核：只有用户显式安装或接管时，才会安装自己的 root LaunchDaemon；接管会停用旧的 `local.meow.headless` 和订阅任务，但保留其文件。

![meow desktop 截图](docs/screenshot.png)

自动组界面（只读，展示内核当前选择）：

![自动组](docs/screenshot-auto.png)

## 功能

- 浏览所有代理组和节点，按区域自动组、分流规则分组展示。
- 在 Selector 组（默认 `节点选择`）里手动切换节点或区域自动组；切换后立即刷新界面。
- 展示订阅额度：剩余流量、套餐到期时间（来自订阅中的 `剩余流量：…` / `套餐到期：…` 信息节点）。
- 展示当前出口链路：`节点选择 → 台湾-自动 → 台湾-IEPL 03`，并递归解析嵌套组。
- 节点搜索、实时延迟、组内延迟测试（仅 Selector 组）。
- 展示本次运行的下行/上行实时速率与会话总量（来自 `/connections`）。
- 连接中断时保留上次快照并显示离线横幅，自动重连。
- 内置 Zed 风格的暗色主题；支持用 `MEOW_API_URL` / `--api-url` 连接其他端口。
- 可选内置内核（P1）：内置 meow 0.30、订阅更新与 TUN，不再依赖外部 meow-headless。

自动组（URLTest/Fallback/LoadBalance）由 meow 内核负责选路，界面按只读处理：查看它们的当前节点和延迟，但不会在组内手动固定节点。这样可以避免“组测速清除 URLTest 手动固定”的副作用，也不会在不知情的情况下改变自动选路。

## 快速开始

要求 macOS 13+ 和完整 Xcode 15.2+（GPUI 构建需要 `xcrun metal`，仅安装 Command Line Tools 不够）；Rust 工具链已在 `rust-toolchain.toml` 固定为 `1.100.1`（gpui-kit 0.11 的依赖需要较新的 std）。

```bash
cd meow-desktop
cargo run
```

首次构建会编译 GPUI 依赖，Intel Mac 上大约需要 10–20 分钟；之后是增量构建。

也可以先不开窗口，只检查 API/额度/当前出口：

```bash
cargo run -- --check
```

```text
连接     外部服务
服务     外部服务 http://127.0.0.1:9090 · v0.30.0
API      http://127.0.0.1:9090
运行目录 /Library/Application Support/meow-desktop
TUN      已启用
订阅     尚无更新记录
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
--api-url <URL>   meow API 地址（默认 http://127.0.0.1:9090）
--secret <SECRET> 可选的 API Bearer token
--check           只读取并打印状态，不打开窗口
-h, --help        帮助
```

环境变量 `MEOW_API_URL`、`MEOW_API_SECRET` 与命令行参数等价。日志级别可用 `RUST_LOG` 调整，默认 `warn,meow_desktop=info`。

### macOS .app

```bash
./scripts/package-macos.sh
open dist/meow-desktop.app
```

### 托管内核

默认行为不变：如果 9090 已有 meow API（例如正在运行的 meow-headless），App 直接使用它。要试内置内核：

```bash
make dev-core      # 从 ../meow-headless 复制 meow/Country.mmdb，并构建 meowctl 到 target/dev-core
cargo run          # BundlePaths 自动发现 target/dev-core
```

- 没有可用服务时，内容区显示 onboarding：填订阅地址安装内置内核，或连接已有服务。
- 标题栏齿轮打开“内核服务”面板：安装/启动/卸载内置内核、切换外部 API、查看状态。
- 内置内核使用 root LaunchDaemon `local.meow.desktop`，首次安装需要管理员授权。检测到旧 `local.meow.headless` 时可选“接管”，会先停用旧 headless 和它的订阅任务（保留文件）；卸载内置内核时会尝试恢复旧 label。
- 订阅由 `local.meow.desktop.subscription` 每 24 小时调用 `meowctl update`：下载、生成、`meow -t` 校验、热加载，再写回 root 配置。
- 服务面板还支持：
  - 自定义 DIRECT 规则（保存后读取已保存的订阅地址并热加载）
  - 立即更新订阅、更换订阅地址
  - App 内置内核版本比已安装新时显示“可更新”，一键升级
  - 打开日志目录
- 诊断：

```bash
target/dev-core/meowctl status
target/dev-core/meowctl status --json
target/dev-core/meowctl upgrade --skip-launchctl --prefix /tmp/meow-test
```

端口、系统代理/TUN 开关还没有 UI；签名、公证和 arm64 见已知限制。macOS 打包脚本会把 `meow`、`Country.mmdb`、`meowctl` 放进 `Contents/Resources/core/`。

## 项目结构

```text
meow-desktop/
├── Cargo.toml                  # 两 crate workspace，默认构建桌面端
├── rust-toolchain.toml         # 1.100.1
├── assets/icons/AppIcon.icns  # macOS 应用图标（打包时写入 Contents/Resources）
├── assets/themes/meow-zed.json # 内嵌的 Zed One Dark 主题
├── docs/screenshot.png         # 离屏渲染生成的截图
├── packaging/Info.plist
├── scripts/package-macos.sh
├── scripts/fetch-core.sh       # 开发环境 staging：target/dev-core
└── crates/
    ├── meow-core/              # 无 GPUI 依赖：API、模型、额度解析、纯状态机
    │   ├── src/{api,error,model,quota,state}.rs
    │   └── tests/api.rs        # tiny_http 模拟 meow API
    ├── meow-service/           # 无 GPUI 依赖：配置生成、服务检测、安装与订阅
    │   ├── src/config.rs       # build-config.rb 的 Rust 移植
    │   ├── src/{installer,service,subscription,paths,settings,authorize,launcher}.rs
    │   ├── src/bin/meowctl.rs  # install/upgrade/reconfigure/run/update/status/build-config
    │   └── tests/fixtures/     # 脱敏订阅与 Ruby 参考输出
    └── meow-desktop/           # lib + bin：UI、主题、任务、CLI
        ├── src/main.rs         # 引导、CLI、--check
        ├── src/app.rs          # MeowApp Entity、顺序轮询、切换/测速任务
        ├── src/theme.rs
        ├── src/format.rs
        └── src/ui/             # TitleBar、Sidebar、Header、List、StatusBar
```

`meow-service` 目前处于 P0：只包含配置生成和 `meowctl build-config/validate`，尚未接入桌面 UI 或 LaunchDaemon。

### 数据流

```text
meow core (内置 LaunchDaemon 或外部 meow-headless, 127.0.0.1:9090)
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

## 测试

```bash
cargo test -p meow-core              # 额度解析、状态机、mock HTTP 集成测试
cargo test -p meow-service           # 配置生成 golden / Ruby 参考对照
cargo test -p meow-desktop --lib     # 区域标签、主题解析
cargo check
cargo clippy --workspace --all-targets -- -D warnings
```

配置生成可以先离线检查：

```bash
cargo run -p meow-service --bin meowctl -- \
  build-config <subscription.yaml> /tmp/config.yaml
cargo run -p meow-service --bin meowctl -- \
  validate --core ../meow-headless/meow --run-dir ../meow-headless --config /tmp/config.yaml
```

### 离屏截图

不依赖 macOS 屏幕录制权限，直接用 GPUI 的 Metal headless renderer 渲染真实界面：

```bash
cargo run -p meow-desktop --features snapshot --example snapshot \
  -- http://127.0.0.1:9090 /tmp/meow.png
```

## 已知限制

- 只在 macOS 13.7 x86_64 + Xcode 15.2 + Rust 1.100.1 上实际构建、链接、渲染验证；gpui-kit 上游文档的基线更高，因此版本被精确固定（`gpui-kit = "=0.11.0"`，其依赖 `gpui-pre = 0.3.14`）。升级前请先跑一遍离屏截图和 `--check`。
- 当前托管内核默认使用 9090/7890，和现有 meow-headless 互斥。安装前会检查端口；选择“接管”会停用 `local.meow.headless` 和 `local.meow.subscription`，卸载内置内核时会尝试恢复旧 label。
- 服务面板支持自定义 DIRECT 规则、立即更新/更换订阅、内核升级和日志；端口、系统代理和 TUN 开关尚未提供 UI。
- `meowctl` 和服务目前是 ad-hoc 签名；公开分发前需要 Developer ID、公证，以及 Apple Silicon 的 arm64 core。
- 额度来自订阅信息节点，可能最多滞后一个订阅更新周期（本机为每天一次）；没有 total/已用字段时不会伪造进度条。无法解析的额度文本（例如“不限”）会原样显示。
- 当前 meow-headless 使用内联节点。若未来配置 `proxy-providers`，provider 成员会以无延迟的占位行保留并可切换；provider 的 `subscriptionInfo` 额度暂未接入，额度仍以订阅信息节点为准。
- 自动组不提供手动固定/恢复自动按钮；这是有意的只读边界。
- 键盘：`Tab` 可聚焦节点列表，`↑`/`↓` 选择，`Enter` 切换；代理组侧边栏目前以鼠标点击为主。
- 不展示 `/connections` 的目标地址、`/traffic/ledger` 的浏览记录或 `/api/subscriptions` 的订阅 URL。
- `docs/screenshot*.png` 来自本机实际订阅（含额度与节点名）；公开分享前可按需替换为脱敏截图。

## License

MIT
