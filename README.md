<p align="center">
  <img src="assets/icons/AppIcon.png" width="128" alt="喵～ App 图标">
</p>

# 喵～（miao）

一个简单的 macOS 代理 App：填上服务商给你的订阅地址，点一下就能用。

它是对 [meow-rs](https://github.com/meow-rs/meow-rs) 的图形界面封装，可以理解为 macOS 上的 Clash Verge 同类产品。

![喵～ 界面](docs/screenshot.png)

## 三步开始

1. 把 Miao.app 拖进“应用程序”并打开。从 GitHub Releases 下载的版本未公证，首次打开若被系统拦截，请在 Finder 里右键选择“打开”。
2. 粘贴订阅地址，点“安装并开启”。
3. 第一次使用时输入一次 Mac 密码。

点一下节点就能切换；右上角齿轮里可更换订阅、重启服务或更新版本。想关掉代理时，点右上角“已连接”，再点“断开连接”。

## 它能做什么

- 不用另装内核或其他软件
- 开启后自动接管网络，断线后自动重连
- 按地区选节点、搜索、测延迟
- 查看剩余流量和套餐到期时间
- 内置 MCP：设置里授权后，让 AI 助手（Claude、Cursor 等）帮你切节点、配直连规则，不用自己研究写法
- 深色界面；仅支持 macOS 13 及以上，Linux / Windows 暂不支持

> 订阅地址由你的代理服务商提供；本应用不提供订阅或节点。

更详细的说明（开发、命令行等）见 [开发与高级用法](docs/DEVELOPMENT.md)。

许可证：MIT，详见 [LICENSE](LICENSE)。
