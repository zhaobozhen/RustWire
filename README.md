<div align="center">

<img src="docs/images/rustwire.png" width="104" height="104" alt="RustWire">

# RustWire

**Local network traffic history for Windows and macOS.**

**English** · [简体中文](README.zh-CN.md)

[![Development version](https://img.shields.io/badge/dev-0.3.1-286ed9)](Cargo.toml)
[![Windows x64](https://img.shields.io/badge/Windows-x64-0078d4)](docs/QUICKSTART.txt)
[![macOS Apple silicon](https://img.shields.io/badge/macOS-Apple%20silicon-444b55)](docs/MAC_QUICKSTART.txt)
[![Rust 2024](https://img.shields.io/badge/Rust-2024-b45332)](docs/DEVELOPMENT.md)

[Features](#features) · [Get started](#start) · [History sync](#sync) · [Shortcuts](#keys) · [Docs](#docs)

</div>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/en/traffic-dark.webp">
  <img src="docs/images/en/traffic-light.webp" width="100%" alt="RustWire · Traffic timeline and usage by app">
</picture>

Select a spike to rank apps and hosts, even after a process exits. Export the filtered results to CSV.

<a name="features"></a>
## ✨ Features

[4K screenshots · Windows · Synthetic data](docs/images/en)

<table>
<tr>
<td width="50%" valign="top">
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/en/hosts-dark.webp">
  <img src="docs/images/en/hosts-light.webp" width="100%" alt="RustWire · Hosts">
</picture>
<br><b>Hosts</b><br>See the service, DNS candidates, IP, and region. Double-click a host to find its apps.
</td>
<td width="50%" valign="top">
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/en/map-dark.webp">
  <img src="docs/images/en/map-light.webp" width="100%" alt="RustWire · World map">
</picture>
<br><b>World map</b><br>Arcs show median TCP round-trip time by region. Hover for individual readings. No active probes.
</td>
</tr>
<tr>
<td width="50%" valign="top">
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/en/connections-dark.webp">
  <img src="docs/images/en/connections-light.webp" width="100%" alt="RustWire · Connections">
</picture>
<br><b>Connections</b><br>Filter by process, IP, port, or protocol. Inspect socket state and transfer rates.
</td>
<td width="50%" valign="top">
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/en/events-dark.webp">
  <img src="docs/images/en/events-light.webp" width="100%" alt="RustWire · Events">
</picture>
<br><b>Events</b><br>Track first connections, new hosts, traffic spikes, and monthly usage alerts with the Windows service.
</td>
</tr>
</table>

**Windows rates:** App and socket rates show one event second with a short delay. A dash means the rate is unavailable, not zero. Late events can still update history. App totals count socket owners, not unique internet bytes: a VPN or proxy can generate its own traffic. Adapter counters are separate.

**GlassWire import:** Drop a static backup containing `glasswire.db` and `stats/`. Only complete intervals before local history are added. Later gaps stay visible.

<a name="start"></a>
## 🚀 Get started

| Platform | Desktop package | Recording |
|---|---|---|
| [Windows x64](docs/QUICKSTART.txt) | Extract the ZIP and run `RustWire.exe`, or install the per-user MSI. | The optional service records per-app traffic and events even after the desktop app quits. |
| [macOS · Apple silicon](docs/MAC_QUICKSTART.txt) | Open `RustWire.app` from the ZIP or DMG. | Start recording in the app. One-second snapshots can miss short connections. Closing the window stops recording unless you enable menu bar recording. |

Development packages are unsigned. [Manual Actions builds](https://github.com/zhaobozhen/RustWire/actions/workflows/ci.yml) require repository access. For an older `0.99.x` Windows MSI, uninstall the old desktop app first; keep the service and history.

**Build from source** with Rust `1.101.0`, plus MSVC and the Windows SDK or Xcode on macOS:

```sh
cargo build --release --workspace --locked
cargo run --release --locked -p rustwire-ui
```

**Switch to English:** Open **设置 → 语言 → English**. The default is Simplified Chinese. The change is immediate and saved locally.

<a name="sync"></a>
## 🔒 History sync

RustWire records metadata, not packet contents. No telemetry. History stays local unless you explicitly publish it.

In **Settings → History sync**, create or join an end-to-end encrypted vault on a synced folder, HTTPS WebDAV, Cloudflare R2, Amazon S3, another S3-compatible store, or Google Drive. Connections start read-only. Each device keeps separate totals. App paths and icons stay local.

Keep the recovery key outside the vault. If Google sign-in isn't preconfigured, import a desktop OAuth client JSON file or enter the client details. [Setup and recovery](docs/HISTORY_SYNC.md)

<a name="keys"></a>
## ⌨️ Shortcuts

Replace `Ctrl` with `⌘` on macOS.

| Keys | Action |
|---|---|
| `Ctrl+F` · `Ctrl+O` · `Ctrl+,` | Search · Import · Settings |
| `Ctrl+I` · `Ctrl+B` · `Ctrl+G` | Details · Move navigation · Group connections by app |
| `Ctrl+L` · `+` / `-` · `0` · `End` | Focus chart · Zoom · All history · Latest five minutes |
| `Enter` · `Esc` | Drill down · Go back |

<a name="docs"></a>
## 📚 Documentation

[Development & CLI](docs/DEVELOPMENT.md) · [Contributor rules](AGENTS.md) · [UI design](docs/DESIGN.md) · [Windows checks](docs/ACCEPTANCE.md)

Built with Rust, [GPUI Kit](https://gpui-kit.com/) and SQLite. Inspired by [GlassWire](https://www.glasswire.com/features/) and [Argus](https://github.com/Ray-lea/Argus). [Data & icons](docs/IP_GEOLOCATION.txt) · [Notices](docs/CRATE_NOTICES.txt)
