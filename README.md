<p align="center">
  <img src="assets/icons/AppIcon.png" width="128" alt="喵～ App 图标">
</p>

# 喵～（miao）

一个简单的 macOS 代理 App：填上服务商给你的订阅地址，点一下就能用。

它是对 [meow-rs](https://github.com/meow-rs/meow-rs) 的图形界面封装，可以理解为 macOS 上的 Clash Verge 同类产品。

<p><a href="docs/images/guide-01-start.png"><img src="docs/images/guide-01-start.png" width="32%" alt="三步开始：粘贴订阅，一键开启" /></a> <a href="docs/images/guide-02-main.png"><img src="docs/images/guide-02-main.png" width="32%" alt="主界面：连接开关、节点列表与延迟" /></a> <a href="docs/images/guide-03-mcp.png"><img src="docs/images/guide-03-mcp.png" width="32%" alt="内置 MCP：逐项授权，AI 可切换节点、添加直连规则" /></a></p>

## 安装

在 [Releases 下载页](https://github.com/kkoshin/miao/releases/latest)（GitHub 发布安装包的地方）下载 `Miao-*-macos-universal.dmg` 或 `.zip`，把 Miao.app 拖进「应用程序」。打开后粘贴订阅地址，点「安装并开启」，按提示输入一次 Mac 密码。

需要 macOS 13 及以上，Intel 与 Apple Silicon 通用。下载的版本未公证，首次打开若被系统拦截，请在 Finder 里右键 Miao.app 选择「打开」。

> 订阅地址由你的代理服务商提供；本应用不提供订阅或节点。

更详细的说明（开发、命令行等）见 [开发与高级用法](docs/DEVELOPMENT.md)。

许可证：MIT，详见 [LICENSE](LICENSE)。
