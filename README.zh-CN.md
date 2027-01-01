<div align="center">

<img src="docs/images/rustwire.png" width="104" height="104" alt="RustWire">

# RustWire

**适用于 Windows 和 macOS 的本地网络流量监控与历史分析工具**

[English](README.md) · **简体中文**

[![开发版本](https://img.shields.io/badge/dev-0.3.2-286ed9)](Cargo.toml)
[![Windows x64](https://img.shields.io/badge/Windows-x64-0078d4)](docs/QUICKSTART.txt)
[![macOS Apple 芯片](https://img.shields.io/badge/macOS-Apple%20silicon-444b55)](docs/MAC_QUICKSTART.txt)
[![Rust 2024](https://img.shields.io/badge/Rust-2024-b45332)](docs/DEVELOPMENT.md)

[功能](#features) · [快速开始](#start) · [历史同步](#sync) · [快捷键](#keys) · [文档](#docs)

</div>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/zh-CN/traffic-dark.webp">
  <img src="docs/images/zh-CN/traffic-light.webp" width="100%" alt="RustWire · 流量时间轴与应用排行">
</picture>

拖选流量峰值，查看当时的应用和远端排行。应用退出后仍可反查历史，筛选结果可导出为 CSV。

<a name="features"></a>
## ✨ 功能

[Windows 实机截图 · 合成数据 · 4K 原图](docs/images/zh-CN)

<table>
<tr>
<td width="50%" valign="top">
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/zh-CN/hosts-dark.webp">
  <img src="docs/images/zh-CN/hosts-light.webp" width="100%" alt="RustWire · 远端">
</picture>
<br><b>远端</b><br>查看品牌、DNS 候选、IP 和地区，反查与该地址通信的应用。
</td>
<td width="50%" valign="top">
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/zh-CN/map-dark.webp">
  <img src="docs/images/zh-CN/map-light.webp" width="100%" alt="RustWire · 世界地图">
</picture>
<br><b>世界地图</b><br>弧线标注各地区 TCP 往返延迟中位数。悬停查看单条连接读数，不主动探测。
</td>
</tr>
<tr>
<td width="50%" valign="top">
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/zh-CN/connections-dark.webp">
  <img src="docs/images/zh-CN/connections-light.webp" width="100%" alt="RustWire · 连接">
</picture>
<br><b>连接</b><br>按进程、IP、端口或协议筛选，查看连接状态和收发速率。
</td>
<td width="50%" valign="top">
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/zh-CN/events-dark.webp">
  <img src="docs/images/zh-CN/events-light.webp" width="100%" alt="RustWire · 事件">
</picture>
<br><b>事件</b><br>查看首次联网、新主机、流量突增和月度配额提醒。需要配套 Windows 服务。
</td>
</tr>
</table>

**Windows 速率**：应用和连接速率按事件发生的秒统计，显示略有延迟。横线表示速率暂不可用，不代表零流量。迟到事件仍可更新历史。应用合计按套接字所属进程统计，VPN 或代理自身也可能产生流量，因此不等于去重后的外网用量。网卡单独计数。

**GlassWire 导入**：拖入包含 `glasswire.db` 和 `stats/` 的静态备份。只补充本机历史开始前的完整时段，不回填后续空档。

<a name="start"></a>
## 🚀 快速开始

| 平台 | 桌面端 | 历史记录 |
|---|---|---|
| [Windows x64](docs/QUICKSTART.txt) | 完整解压 ZIP 后运行 `RustWire.exe`，或用 MSI 为当前用户安装。 | 可选后台服务在桌面端退出后仍会记录应用流量和事件。 |
| [macOS · Apple 芯片](docs/MAC_QUICKSTART.txt) | 从 ZIP 或 DMG 打开 `RustWire.app`。 | 在应用内开启记录。每秒一次的快照可能遗漏短连接。默认关窗即停，可选择在菜单栏继续记录。 |

开发包未签名。下载 [Actions 手动构建产物](https://github.com/zhaobozhen/RustWire/actions/workflows/ci.yml)需要仓库访问权限。若安装过 Windows `0.99.x` MSI，请先卸载旧桌面端，保留服务和历史。

**源码构建**需要 Rust `1.101.0`。Windows 另需 MSVC 和 Windows SDK，macOS 另需 Xcode。

```sh
cargo build --release --workspace --locked
cargo run --release --locked -p rustwire-ui
```

**切换语言：** 打开「设置 → 语言」，选择简体中文或 English。默认简体中文，切换立即生效并在本机保存。

<a name="sync"></a>
## 🔒 历史同步

RustWire 只记录流量元数据，不采集通信内容，不发送遥测。只有明确开启发布后，历史才会上传。

在「设置 → 历史同步」中创建或连接端到端加密的同步库。支持同步文件夹、HTTPS WebDAV、Cloudflare R2、Amazon S3、其他兼容 S3 的存储和 Google Drive。连接后默认只读，各设备独立统计。应用路径和图标留在本机。

恢复密钥请另存到同步库之外。若未预置 Google 登录配置，可导入桌面 OAuth 客户端 JSON 或手动填写。[配置与恢复](docs/HISTORY_SYNC.md)

<a name="keys"></a>
## ⌨️ 快捷键

macOS 将 `Ctrl` 换成 `⌘`。

| 按键 | 操作 |
|---|---|
| `Ctrl+F` · `Ctrl+O` · `Ctrl+,` | 搜索 · 导入 · 设置 |
| `Ctrl+I` · `Ctrl+B` · `Ctrl+G` | 详情 · 切换导航位置 · 按应用分组连接 |
| `Ctrl+L` · `+` / `-` · `0` · `End` | 聚焦图表 · 缩放 · 全部历史 · 最近五分钟 |
| `Enter` · `Esc` | 反查 · 返回 |

<a name="docs"></a>
## 📚 文档

[开发与命令行](docs/DEVELOPMENT.md) · [协作约定](AGENTS.md) · [交互设计](docs/DESIGN.md) · [Windows 验收](docs/ACCEPTANCE.md)

基于 Rust、[GPUI Kit](https://gpui-kit.com/) 和 SQLite 构建。参考 [GlassWire](https://www.glasswire.com/features/) 与 [Argus](https://github.com/Ray-lea/Argus)。[数据与图标](docs/IP_GEOLOCATION.txt) · [第三方声明](docs/CRATE_NOTICES.txt)
