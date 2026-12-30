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

只支持与样本布局一致、已停止写入的完整本地备份。清单 SHA256.csv 存在时严格核对。遇配套 WAL、SHM 或回滚日志会拒绝处理，缺少对应主文件的孤立 WAL/SHM 仅计数。请保留原件，不要通过删除日志强行导入。

输出必须是备份目录以外的独立 .sqlite 文件。每个文件对应一个批次，同源重跑校验后跳过，其他已有文件不会被覆盖。回退时关闭查询并移走该批次文件即可；强制中断可能留下未发布的 .rwtmp 暂存文件。summary 会扫描历史库校验行数、时间边界和字节总量。

当前只保留应用 ID、原始端点等流量字段，不含可读应用名称、域名映射或图形界面。请保留完整原始备份，转换库不是它的替代品。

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
