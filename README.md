# RustWire

Windows 原生网络流量监控与历史分析工具。选中流量曲线上的一个峰值，找出当时传输数据的应用，再追到它访问的主机和端口。历史记录保存在本机。

桌面端不需要管理员权限。0.1.0 提供独立的 GlassWire 离线历史；0.2 起可选装开机采集服务。所有版本均不修改防火墙。

## 0.4 事件与数据管理

- 「事件」（Ctrl+5）列出本机首次联网、新主机、应用速率突增和月度配额。单击定位到相关时段。「事件规则」可分别关闭、设定突增阈值和套餐；托盘提示默认关闭，只提示有新事件。
- 0.4 服务在写入时去重。突增按应用、秒级发送和接收的总和计算，冷却 10 分钟；配额按 Windows 本地自然月统计。回环流量、网卡汇总和导入记录不进入事件计算。历史导入不回放提醒。
- 旧服务可继续使用。兼容模式仅在桌面端运行期间观察新活动，首次联网/主机仅指本次会话、突增用整机量；0.2.0 的主机提醒仅统计 UDP。要使用完整持久化事件、逐连接速率、DNS 关联和本机快照，请手动升级后台服务。
- 区间表格的下载按钮导出全部筛选页到 CSV，包含 UTC 边界和原始字节。导出不覆盖目标，取消或数据变化会放弃临时文件。导入批次可另存为独立 .sqlite，拖回窗口恢复。
- 「设置 → 数据管理」操作的是本机服务库。清理会移除选区内所有应用的完整时间桶，与当前搜索无关。清理和恢复先保留原库，再切换到校验后的副本；恢复后新旧记录不叠加。如果想找回切换之后的记录，选择对应的“恢复前”快照。快照保存在原机器的服务目录内，并非异地容灾。上限 12 份，可手动移除非初始快照。大操作可能造成采集队列溢出，状态栏会报告缺测。
- 导出的表格和副本均可能含有敏感联网数据，请仅保存到可信位置。

## 0.3 连接分析

「连接」或 Ctrl+4 打开 Windows 本机连接表，无需提权。按 TCP / UDP / 监听 / 已建立过滤，搜索进程名、地址、`pid:1234`、`:443` 或多条件。空格暂停刷新，选中行后可以查看本地、远端、进程启动时间、路径与历史。已消失的连接保留选中快照并明确标注，UDP 只显示本地绑定。

连接速率只在进程创建时间和端点都匹配时显示；旧服务无逐连接接口时显示未知。0.3 服务可被动关联 Windows DNS 完成事件，只保留与实际连接地址匹配的近期解析候选，标出来源与时间。IP 不替换为域名，不向外查询。只有升级后台后才能使用新事件源。

## 0.2.1 后台采集与实时查看

后台程序为 `rustwire-service.exe`，`--status` 在普通用户下读取当前状态，`--check` 在临时目录自检。只有显式以管理员运行 `--install` 才安装或升级本机 RustWire 服务。服务开机自动启动，独立于 GUI。应用层流量与网卡字节不相加，回环另计，缺测不补零。访问仅限本机安装用户和系统。管理员运行 `--rollback` 回退已有的上版服务，`--uninstall` 移除服务、保留数据。发布、签名和推送仍需另行授权。

首次发现服务时，桌面端默认跟随最近五分钟。点击「实时」暂停画面，按 End 回到最新；选区、详情与查询不影响服务写入。右上来源按钮切换本机与 GlassWire，网卡页单独显示每个接口的速率，未安装服务也可查看。托盘按钮隐藏窗口，单击托盘图标恢复。关闭窗口只退出桌面端。

0.2.0 的 TCP 接收端点可能指向本机，不能据此判定远端。0.2.1 按 TCP 套接字方向和 UDP 报文方向分别解读。升级时旧接收数据保留字节并在查询中标为未归因。新桌面端可连接旧服务，会显示兼容提示；服务升级需要管理员操作，不能只替换桌面端。

## 快速开始

从本地便携包完整解压到可写目录，双击 `RustWire.exe`。如果程序旁的 `Library` 已有导入批次，会直接打开历史；否则在「设置」选择或拖入 GlassWire 备份，预检后确认导入。请只分享空白 ZIP，不要分享含私人历史的程序目录。

## 打开桌面版

源码构建后运行 `target\release\rustwire-desktop.exe`。每次只查看一个来源，避免叠加统计。可在「设置 → 本机历史库」中切换、撤销和恢复批次。撤销保留可恢复文件，不删除原始备份。

- 默认查看**备份结束前 5 分钟**。单击图表固定时间点，拖选区间后表格同步刷新，点「放大到所选」放大，Esc 清除选区。滚轮以指针为中心缩放，Shift 拖动平移，双击回到全部，右键回到最近 5 分钟。概览条可平移选框或拖动较宽选框的端点。
- 「自定义」日历的色条显示每天的记录覆盖时间。单击两天选定范围，双击选择整天。时间为本地时间；只填日期时包含结束日。以秒为单位的时间区间不包含终点。存在夏令时歧义时可使用带时差的 ISO 时间。Ctrl+L 聚焦图表后，左右键逐点移动（Shift 加速）、上下键选择行、Enter 反查、Home 首点、End 最近、0 全部。
- 单击表格行展开详情，双击应用或主机反查另一侧。搜索支持名称、路径、域名和 IP，`app:` 和 `host:` 可指定列表；普通关键词不改变图表统计。`:443` 按远程端口限定数据，`#数字` 按原始协议编号筛选。域名来自历史映射，不做在线解析。
- `Ctrl+1/2/3` 切换历史、应用和主机，`Ctrl+F` 搜索、`Ctrl+O` 导入、`Ctrl+I` 详情、`Ctrl+B` 切换导航、`Ctrl+L` 聚焦图表、`Esc` 返回。
- 默认使用 `%LOCALAPPDATA%\RustWire\Library`。可执行文件旁已有 `Library` 目录则启用便携模式；开发时可传 `--library <目录>` 隔离测试。不要将有数据的便携目录分享给他人。

布局与视觉约定见 [DESIGN.md](docs/DESIGN.md)。

## 命令行预检、离线导入和校验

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

v3 历史库包含离线解析的应用名、路径、备份内嵌的可用应用图标、IPv4/IPv6 端点和域名映射。不会执行历史路径中的软件，也不会联网获取图标。v2 历史库可继续只读打开，不会自动升级。映射来自整份备份，不能证明当时访问了具体域名。保留原始备份；dev.1 的 v1 文件仍可以命令行校验，查看新维度请导入新文件。

## 产品方向（含后续版本）

- **一条时间轴**：实时、5 分钟、1 小时、24 小时、7 天、30 天、全部和自定义。拖选区间联动统计表；应用与主机可反向过滤曲线。
- **一份本地历史**：保留原始字节数、时间精度和来源。不同精度的同一段流量只计算一次。未采集与零流量分开显示。
- **两种运行方式**：离线查看无需管理员权限；安装采集服务后开机记录、关闭窗口仍记录，日常 GUI 非提权运行。

功能参考 [GlassWire](https://www.glasswire.com/features/)，窗口和交互参考 [Argus](https://github.com/Ray-lea/Argus)。使用 Rust 2024、GPUI / GPUI Kit、Windows API、SQLite；不依赖云账户或浏览器运行时。不复制参考项目的代码、图标和品牌。详见 [开发路线及验收标准](docs/ROADMAP.md)。

## GlassWire 数据准备

选择**已经停止写入的完整备份目录**，包括 `glasswire.db` 和同级 `stats/` 下的统计分片。若有同名 `-wal` / `-shm` 一起保留。不要移动、清理或覆盖仍在使用的数据库。仅有主库不能还原流量。参考 [GlassWire 备份说明](https://www.glasswire.com/userguide/)。

备份、转换后的历史、日志与含应用或主机的截图均可能包含敏感信息。请勿提交到仓库或附在公开问题中。RustWire 不导入授权、账号、防火墙设置，不发送联网记录。

## 开发

面向 Windows 10/11 x64。使用 Rust 2024、GPUI、GPUI Kit、D3D11 与 SQLite。安装稳定版 Rust MSVC 工具链、Visual Studio C++ Build Tools 和 Windows SDK。在仓库根目录运行：

```powershell
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo build --workspace --release --locked
```

本地验收使用 Rust 1.101.0 和 Windows 11。便携构建在独立 PowerShell 会话设置 `$env:CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS='-C target-feature=+crt-static'`，再运行 `cargo build --workspace --release --locked --target x86_64-pc-windows-msvc`。分发只取两个程序、快速开始说明、第三方声明、校验清单和**空** Library 目录，禁止递归打包已使用的数据目录。

### 隔离验证

以下命令只用合成样本，首次运行时 `.local/demo` 应不存在。QA 构建使用独立目标目录，避免替换日常运行的程序。

```powershell
cargo run --release --locked -p rustwire-glasswire --example sample -- .local/demo
cargo run --release --locked -p rustwire-ui -- --library .local/demo/Library

# 回归：GPUI 进程内输入、D3D11 截图与断言记录。只对合成样本启用。
New-Item -ItemType Directory -Force .local/qa | Out-Null
$env:RUSTWIRE_QA_DIR = (Resolve-Path .local/qa).Path
$env:RUSTWIRE_QA_SIZE = '1200x780'
$env:RUSTWIRE_QA_VIEW = 'inputs'
cargo run --release --locked --target-dir target/qa -p rustwire-ui --features ui-qa -- --library .local/demo/Library
Get-Content .local/qa/tests.log
if (Select-String -Path .local/qa/tests.log -Pattern '^FAIL') { throw '输入回归失败' }
```

独立计时：`cargo run --release --locked -p rustwire-glasswire --example measure -- <历史库.sqlite>`。大样本压测和验收口径见 [开发路线](docs/ROADMAP.md)。

开发约定见 [AGENTS.md](AGENTS.md)。功能状态以路线中的完成项和实际测试结果为准。
