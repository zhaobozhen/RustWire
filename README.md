# RustWire

Windows 原生网络流量监控与历史分析工具。选中流量曲线上的一个峰值，找出当时传输数据的应用，再追到它访问的主机和端口。历史记录保存在本机。

**状态：0.1.0 开发中，未发布。** 第一版是可离线使用的 GlassWire 历史查看器，不需要安装采集服务。开机采集属于 0.2.0，不要把打开过历史库误认为已开始监控。

## 当前可用：命令行预检、离线导入和校验

先按下方开发说明完成 release 构建。在仓库根目录打开 PowerShell，输入备份根目录（不含引号）：

```powershell
$backup = Read-Host 'GlassWire 备份根目录'
$tool = '.\target\release\rustwire.exe'
New-Item -ItemType Directory -Force .local | Out-Null
& $tool inspect $backup
& $tool import $backup .local\history.sqlite
& $tool summary .local\history.sqlite
```

支持与样本布局一致的静态备份目录，也可选择主库文件或原始文件名的单个统计分片。后者没有应用元数据。完整目录中的 SHA256.csv 存在时严格核对。配套 WAL 仅在隔离副本上恢复，孤立 WAL/SHM 仅计数。遇到活动写入、无法校验的帧、断尾或回滚日志时请制作新的完整静态备份。

输出必须是备份目录以外的独立 .sqlite 文件。每个文件对应一个批次，同源重跑校验后跳过，其他已有文件不会被覆盖。回退时关闭查询并移走该批次文件即可；中断后可以用相同备份和输出路径重试，从 .rwtmp 的已提交分片继续。summary 会扫描历史库校验行数、时间边界和字节总量。

v2 历史库包含离线解析的应用名、路径、IPv4/IPv6 端点和域名映射。映射来自整份备份，不能证明当时访问了具体域名。保留原始备份；dev.1 的 v1 文件仍可以命令行校验，查看新维度请导入新文件。

## 产品设计

- **一条时间轴**：实时、5 分钟、1 小时、24 小时、7 天、30 天、全部和自定义。拖选区间联动统计表；应用与主机可反向过滤曲线。
- **一份本地历史**：保留原始字节数、时间精度和来源。不同精度的同一段流量只计算一次。未采集与零流量分开显示。
- **两种运行方式**：离线查看无需管理员权限；安装采集服务后开机记录、关闭窗口仍记录，日常 GUI 非提权运行。

功能参考 [GlassWire](https://www.glasswire.com/features/)，窗口和交互参考 [Argus](https://github.com/Ray-lea/Argus)。使用 Rust 2024、GPUI / GPUI Kit、Windows API、SQLite；不依赖云账户或浏览器运行时。不复制参考项目的代码、图标和品牌。详见 [开发路线及验收标准](docs/ROADMAP.md)。

## GlassWire 数据准备

选择**已经停止写入的完整备份目录**，包括 `glasswire.db` 和同级 `stats/` 下的统计分片。若有同名 `-wal` / `-shm` 一起保留。不要移动、清理或覆盖仍在使用的数据库。仅有主库不能还原流量。参考 [GlassWire 备份说明](https://www.glasswire.com/userguide/)。

备份、转换后的历史、日志与含应用或主机的截图均可能包含敏感信息。请勿提交到仓库或附在公开问题中。RustWire 不导入授权、账号、防火墙设置，不发送联网记录。

## 开发

面向 Windows 10/11 x64。安装稳定版 Rust MSVC 工具链、Visual Studio C++ Build Tools 和 Windows SDK。在仓库根目录运行：

```powershell
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo build --workspace --release --locked
```

开发约定见 [AGENTS.md](AGENTS.md)。功能状态以路线中的完成项和实际测试结果为准。
