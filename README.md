<p align="center">
  <img src="assets/icons/AppIcon.png" width="128" alt="喵～ App 图标">
</p>

# 喵～（miao）

一个简单的 macOS 代理 App：填上服务商给你的订阅地址，点一下就能用。

它是对 [meow-rs](https://github.com/meow-rs/meow-rs) 的图形界面封装，可以理解为 macOS 上的 Clash Verge 同类产品。

![喵～：三步开始、主界面、内置 MCP](docs/images/guide-overview.png)

## 安装

在 [Releases 下载页](https://github.com/kkoshin/miao/releases/latest)（GitHub 发布安装包的地方）下载 `Miao-*-macos-universal.dmg` 或 `.zip`，把 Miao.app 拖进「应用程序」。打开后粘贴订阅地址，点「安装并开启」，按提示输入一次 Mac 密码。

需要 macOS 13 及以上，Intel 与 Apple Silicon 通用。下载的版本未公证，首次打开若被系统拦截，请在 Finder 里右键 Miao.app 选择「打开」。

> 订阅地址由你的代理服务商提供；本应用不提供订阅或节点。

更详细的说明（开发、命令行等）见 [开发与高级用法](docs/DEVELOPMENT.md)。

许可证：MIT，详见 [LICENSE](LICENSE)。
