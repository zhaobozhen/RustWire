# RustWire

Windows 原生网络流量监控与历史分析工具。选中流量曲线上的一个峰值，找出当时传输数据的应用，再追到它访问的主机和端口。历史记录保存在本机。

**1.0.0-rc.3 · Windows x64**。桌面端和离线查看无需管理员权限。实时按应用采集依赖可选的系统服务。没有云账户、广告、遥测或额外驱动，不修改防火墙。此候选版在 Windows 11 本机开发验证，未签名、未公开发布。Windows 10、真实冷启动与 72 小时持续运行仍是正式发版的验收条件。

## 快速开始

1. 完整解压 ZIP 到可写的本地目录，双击 `RustWire.exe`；或用 MSI 安装当前用户的桌面端，从开始菜单打开。MSI 数字版本 0.99.3 对应 RC3，以便将来升级到 1.0.0。
2. 「设置 → 本机监控」可安装或更新后台。程序只在确认按钮被点击后请求 Windows UAC，不能绕过系统授权。未更新后台时可继续查看旧服务数据。无服务时仍可看网卡、连接和离线历史。
3. 从「设置」选择或直接拖入 GlassWire 静态备份。每个来源单独统计；已安装服务时用图表上方的来源按钮在本机和历史库之间切换。只分享空白 ZIP，不要分享含私人历史的程序目录。

### 选择数据来源

| 想做什么 | 入口 | 是否需要后台服务 |
| --- | --- | --- |
| 查看已备份的 GlassWire 历史 | 拖入静态备份目录，或点「导入」 | 不需要 |
| 看本机网卡或活动连接 | 网卡（Ctrl+6）、连接（Ctrl+4） | 基本视图不需要 |
| 开机记录应用流量，关窗也能查询历史 | 设置 → 本机监控 | 需要，首次安装或升级手动提权 |
| 逐连接速率、带时间的 DNS 候选、持久事件、快照恢复 | 对应页面及设置 → 数据管理 | 建议使用配套 RC3 服务 |

**旧后台可以继续运行。** 更新桌面端不会替你安装或更换服务。0.2.0 的 TCP 接收端点不可靠，保留接收总量，归属不明的远端不作猜测。服务和桌面端版本可分别在「设置 → 本机监控」和底部状态栏查看。

[随包使用说明](docs/QUICKSTART.txt) · [开发路线及验收记录](docs/ROADMAP.md) · [交互设计](docs/DESIGN.md) · [实机复测步骤](docs/ACCEPTANCE.md)

## 时间轴与快捷键

源码构建后运行 `target\release\rustwire-desktop.exe`。每次只查看一个来源，避免叠加统计。可在「设置 → 本机历史库」中切换、撤销和恢复批次。撤销保留可恢复文件，不删除原始备份。

- 默认查看**最近 5 分钟**；浏览备份时以备份终点为准。单击图表固定时间点，拖选区间后表格同步刷新，点「放大到所选」放大，Esc 清除选区。滚轮以指针为中心缩放，Shift 拖动平移，双击回到全部，右键回到最近 5 分钟。概览条可平移选框或拖动较宽选框的端点。
- 在曲线上停留，顶部标签显示指针处的速率，提示框按所在时间桶的字节数列出最多 5 个应用；已限定应用时改列主机。隐藏一条曲线可按另一方向排序。多桶合并时明确区分平均值、峰值与累计用量；上下行峰值不一定同时发生。空间不足时缩减列表。
- 跟随时按 `+` / `-` 或点放大镜，以最新记录为右端缩放（滚动窗口最长跟随 6 小时）。滚轮缩放、平移或固定游标会暂停跟随，Esc 清除游标后仍停在原区间，End 回到最近五分钟。
- 「自定义」日历的色条显示每天的记录覆盖时间。单击两天选定范围，双击选择整天。时间为本地时间；只填日期时包含结束日。以秒为单位的时间区间不包含终点。存在夏令时歧义时可使用带时差的 ISO 时间。Ctrl+L 聚焦图表后，左右键逐点移动（Shift 加速）、上下键选择行、Enter 反查、Home 首点、End 最近、0 全部。
- 本机历史降精度后，日历仍按实际记录秒数计时，不能把只有几个观测点的一小时算作整小时。跨本地午夜的残缺小时无法确定两日各占多少秒时，显示可确认的下限。旧服务返回的覆盖区间与累计秒数不一致时提示覆盖信息不可用，不补齐缺测。
- 「今天」「昨天」按本地自然日选择，不是最近 24 / 48 小时。本机日历中点击「固定结束时间」可改为「跟随最新记录」，保留起点并向右延长，跨度超过 6 小时后每分钟更新。日期和完整时刻采用 Windows 区域格式；编辑框使用年在前的日期，支持 `2026/4/5 08:15`、`2026-04-05` 和含时差的 ISO 时间。导出文件名仍使用不含斜杠的 ISO 日期。
- 单击表格行展开详情，双击应用或主机反查另一侧。搜索支持名称、路径、域名和 IP，`app:` 和 `host:` 可指定列表；普通关键词不改变图表统计。`:443` 按远程端口限定数据，`#数字` 按原始协议编号筛选。域名来自历史映射，不做在线解析。
- `Ctrl+1/2/3` 切换历史、应用和主机，`Ctrl+F` 搜索、`Ctrl+O` 导入、`Ctrl+I` 详情、`Ctrl+B` 切换导航、`Ctrl+L` 聚焦图表、`Esc` 返回。
- `Ctrl+4/5/6` 分别打开连接、事件、网卡。`Ctrl+Shift+T` 或标题栏图钉切换窗口置顶。侧栏顶部按钮收起和展开，拖动右缘调宽，双击复位；右缘获得焦点后支持左右键、Home 和 End。图表下方分隔线可拖动，双击恢复默认比例。位置、宽度、图表比例和置顶状态随本机库保存。
- 默认使用 `%LOCALAPPDATA%\RustWire\Library`。可执行文件旁已有 `Library` 目录则启用便携模式；开发时可传 `--library <目录>` 隔离测试。不要将有数据的便携目录分享给他人。

布局与视觉约定见 [DESIGN.md](docs/DESIGN.md)。

## 连接分析

「连接」或 Ctrl+4 打开 Windows 本机连接表，无需提权。按 TCP / UDP / 监听 / 已建立过滤，搜索进程名、地址、`pid:1234`、`:443` 或多条件。空格暂停刷新，选中行后可以查看本地、远端、进程启动时间、路径与历史。已消失的连接保留选中快照并明确标注，UDP 只显示本地绑定。

`Ctrl+G` 或列表上方的分组按钮切换为按应用查看。先筛选和排序，再按完整路径归组；只有一条的应用直接显示连接。点击箭头、双击组名或按 Enter 展开和折叠，左右键也可操作。搜索时自动展开，清空搜索后恢复手动状态。眼睛按钮只隐藏 PID 0，不隐藏进程身份暂时未知的其他连接。显示模式及最近 128 个展开组会保存到当前库的设置中，只写分组摘要，不写路径或地址。

连接速率只在进程创建时间和端点都匹配时显示；旧服务无逐连接接口时显示未知。0.3 及以上服务可被动关联 Windows DNS 完成事件，只保留与实际连接地址匹配的近期解析候选，标出来源与时间。IP 不替换为域名，不向外查询。只有升级后台后才能使用新事件源。

双击连接或选中后按 Enter，按应用身份查看最近一小时的历史。先匹配可执行文件完整路径，不把同名程序或同 PID 的其他进程合并。已知远端时同时限定地址、协议和远程端口；UDP 绑定、监听等没有远端的记录只限定应用与协议。该范围包含同一应用符合条件的所有连接，不代表某一个套接字的生命周期。找不到可确认的应用时不跳到全机统计。按 Esc 可取消范围。

本机应用与连接页可显示正在运行的程序已有的窗口图标。只在内存中匹配，找不到已验证的可见窗口时使用通用图标。不加载网络资源、不打开历史记录里的可执行文件，也不获取窗口标题。GlassWire 页仍只使用备份自带的图标。

带有应用 ID 或地址的事件可直接限定时间轴和排行；旧服务若只能提供应用名称，明确提示仅筛选列表。

## 事件与数据管理

- 「事件」（Ctrl+5）列出本机首次联网、新主机、应用速率突增和月度配额。单击定位到相关时段。「事件规则」可分别关闭、设定突增阈值和套餐；托盘提示默认关闭，只提示有新事件。
- 0.4 及以上服务在写入时去重。突增按应用、秒级发送和接收的总和计算，冷却 10 分钟；配额按 Windows 本地自然月统计。回环流量、网卡汇总和导入记录不进入事件计算。历史导入不回放提醒。
- 旧服务可继续使用。兼容模式仅在桌面端运行期间观察新活动，首次联网/主机仅指本次会话、突增用整机量；0.2.0 的主机提醒仅统计 UDP。要使用完整持久化事件、逐连接速率、DNS 关联和本机快照，请手动升级后台服务。
- 区间表格的下载按钮导出全部筛选页到 CSV，包含 UTC 边界和原始字节。导出不覆盖目标，取消或数据变化会放弃临时文件。导入批次可另存为独立 .sqlite，拖回窗口恢复。
- 「设置 → 数据管理」操作的是本机服务库。清理会移除选区内所有应用的完整时间桶，与当前搜索无关。清理和恢复先保留原库，再切换到校验后的副本；恢复后新旧记录不叠加。如果想找回切换之后的记录，选择对应的“恢复前”快照。快照保存在原机器的服务目录内，并非异地容灾。上限 12 份，可手动移除非保护快照。大操作可能造成采集队列溢出，状态栏会报告缺测。
- 确认前按 Esc、切换页面或断开服务会使待确认操作失效。服务在最后提交前再次检查取消请求。快照被占用、含有额外文件或校验值已变化时拒绝删除，先关闭占用程序并确认文件完整，不要自行修改服务目录。
- 导出的表格和副本均可能含有敏感联网数据，请仅保存到可信位置。

## 后台采集与实时查看

**RC3 服务维护修正（SCM1）**：此前 Windows x64 安装器在已有服务上查询配置可能返回 1783，操作在停服前中止。使用本次修正后重新构建的程序；不要把新服务程序单独塞进旧桌面包，两者有文件校验绑定。普通用户可在新版程序目录运行 `RustWire-Service.exe --check-registration` 核对路径和启动类型，不请求管理员权限。通过只代表能读取原服务配置；是否升级完成以 `--status` 的实际版本和写入进度为准。

点击左下角采集状态，或在「设置 → 本机监控」展开「诊断」，可查看桌面和服务版本、启动时间、采样、最近一次提交与丢失计数。复制摘要只会写入剪贴板，不会发送到服务器，不含应用、用户路径、端点或网卡名称。旧服务无法回答的字段标为「未提供」。

首次启动时，如果服务稍后才写入第一批数据，空白页会自动进入实时视图；不会打断正在浏览的导入历史。自动刷新中断时标出上次已确认的结果，恢复后再更新。主动更换来源或筛选条件的查询失败时，不沿用其他范围的画面。

RC2 的存储修正：跨午夜追赶数据、上月延迟到达的记录和缺测标记同批提交。归档时不跨越 0.2.0 旧 TCP 归因边界，边界所在时间桶可保留更高精度。系统时间大幅回拨到已合并时间桶时拒绝覆盖，按存储异常处理。以上修正需更新服务，单独启动新版桌面端不会更改后台。

新服务的 `--status` 将 ETW 事件丢失（`lost`）、入队溢出（`dropped`）、最终未写入（`unsaved`）与正在排队（`pending`）分开。短暂 SQLite 锁竞争只在确认事务回滚后有限重试。明确失败的批次不计入用量，恢复写入时标记缺测。计数为本次服务进程累计，旧后台没有提供的新字段不能用来推断过去没有失败。

后台程序为 `rustwire-service.exe`，`--status` 在普通用户下读取当前状态，`--check` 在临时目录自检。只有显式以管理员运行 `--install` 才安装或升级本机 RustWire 服务。服务开机自动启动，独立于 GUI。应用层流量与网卡字节不相加，回环另计，缺测不补零。访问仅限本机安装用户和系统。管理员运行 `--rollback` 回退已有的上版服务，`--uninstall` 移除服务、保留数据。发布、签名和推送仍需另行授权。

首次发现服务时，桌面端默认跟随最近五分钟。点击「实时」暂停画面，按 End 回到最新；选区、详情与查询不影响服务写入。右上来源按钮切换本机与 GlassWire，网卡页单独显示每个接口的速率，未安装服务也可查看。托盘按钮隐藏窗口，单击托盘图标恢复。关闭窗口只退出桌面端。

0.2.0 的 TCP 接收端点可能指向本机，不能据此判定远端。自 0.2.1 起按 TCP 套接字方向和 UDP 报文方向分别解读。升级时旧接收数据保留字节并在查询中标为未归因。新桌面端可连接旧服务，会显示兼容提示；服务升级需要管理员操作，不能只替换桌面端。

### 安装、更新和卸载

- MSI 是当前用户安装，不含自定义操作，不调用系统服务安装。安装在 `%LOCALAPPDATA%\Programs\RustWire`，可从 Windows「已安装的应用」卸载。关闭桌面端再升级。回退桌面端请先卸载新版，再运行旧版安装包，个人数据不属于 MSI 文件组件。
- 桌面端与服务分别维护。要停止自动采集，先在「设置 → 本机监控」卸载服务，再卸载桌面端。卸载不删除已收集的数据。服务在 `%ProgramFiles%\RustWire`，采集库在 `%ProgramData%\RustWire`，受系统 ACL 保护。使用最初安装服务的管理员账户维护。
- RC2 服务更新：先为整个历史库预留一份副本的可用空间和一个快照名额。停止写入后在副本上启动新版，旧程序和它最后使用的数据库成对保留。「回退版本」只切换到校验匹配的那对程序和记录；当前数据会另保留为快照，**不合并两段时间线**。旧版可能不能操作快照。缺少配对信息的早期回退文件、程序或数据校验失败时不猜测恢复目标。「服务回退点」不能手动移除。安装期间避免关机。
- 服务只公开带进程校验、访问控制、大小限制和超时的本地命名管道。读取失败、积压或事件丢失会标注，数据不补零。旧 0.2.0 的入站 TCP 字节仍计入应用合计，但地址和端口无法追溯，不能把它们当作真实远端。

## GlassWire 数据准备

选择**已经停止写入的完整备份目录**，包括 `glasswire.db` 和同级 `stats/` 下的统计分片。若有同名 `-wal` / `-shm` 一起保留。不要移动、清理或覆盖仍在使用的数据库。仅有主库不能还原流量。参考 [GlassWire 备份说明](https://www.glasswire.com/userguide/)。

备份、转换后的历史、日志与含应用或主机的截图均可能包含敏感信息。请勿提交到仓库或附在公开问题中。RustWire 不导入授权、账号、防火墙设置，不发送联网记录。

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

## 产品设计

- **一条时间轴**：实时、5 分钟、1 小时、24 小时、7 天、30 天、全部和自定义。拖选区间联动统计表；应用与主机可反向过滤曲线。
- **一份本地历史**：保留原始字节数、时间精度和来源。不同精度的同一段流量只计算一次。未采集与零流量分开显示。
- **两种运行方式**：离线查看无需管理员权限；安装采集服务后开机记录、关闭窗口仍记录，日常 GUI 非提权运行。

功能参考 [GlassWire](https://www.glasswire.com/features/)，窗口和交互参考 [Argus](https://github.com/Ray-lea/Argus)。使用 Rust 2024、GPUI / GPUI Kit、Windows API、SQLite；不依赖云账户或浏览器运行时。不复制参考项目的代码、图标和品牌。详见 [开发路线及验收标准](docs/ROADMAP.md)。

## 开发

面向 Windows 10/11 x64。使用 Rust 2024、GPUI、GPUI Kit、D3D11 与 SQLite。安装稳定版 Rust MSVC 工具链、Visual Studio C++ Build Tools 和 Windows SDK。在仓库根目录运行：

```powershell
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo build --workspace --release --locked
```

本地验收使用 Rust 1.101.0 和 Windows 11。便携构建在独立 PowerShell 会话设置 `$env:CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS='-C target-feature=+crt-static'`，再运行 `cargo build --workspace --release --locked --target x86_64-pc-windows-msvc`。分发只取三个程序、快速开始说明、第三方声明、校验清单和**空** Library 目录，禁止递归打包已使用的数据目录。

### 隔离验证

以下命令使用合成样本，首次运行时 `.local/demo` 应不存在，缺少的父目录由 sample 创建。截图模式须显式指定 `--library`，并核对生成器写在 Library 外的 `synthetic-fixture.txt` 与库中的批次。缺标记或混入其他批次时拒绝截图。QA 构建使用独立目标目录，避免替换日常运行的程序。

```powershell
cargo run --release --locked -p rustwire-glasswire --example sample -- .local/demo

# 回归：GPUI 进程内输入、D3D11 截图与断言记录。只对合成样本启用。
New-Item -ItemType Directory -Force .local/qa | Out-Null
$env:RUSTWIRE_QA_DIR = (Resolve-Path .local/qa).Path
$env:RUSTWIRE_QA_SIZE = '1200x780'
$env:RUSTWIRE_QA_VIEW = 'inputs'
cargo run --release --locked --target-dir target/qa -p rustwire-ui --features ui-qa -- --library .local/demo/Library
Get-Content .local/qa/tests.log
if (Select-String -Path .local/qa/tests.log -Pattern '^FAIL') { throw '输入回归失败' }
```

**混合来源验证**：仅在临时目录复制一份已导入的历史库，保持 `Library/glasswire-<指纹>.sqlite` 布局，不复制旧设置。在 Library 的上级目录创建 `qa-copy.txt`，写入 `RustWire disposable QA copy`，用 `--library` 指定这份副本。设置 `RUSTWIRE_QA_VIEW=live-mixed` 和新的 `RUSTWIRE_QA_DIR`，运行同一个 QA 构建。此模式需要正在采集的服务，只写临时副本的偏好设置，不截图、不修改服务库。检查 `tests.log` 的来源切换、收发量和过期查询断言。

改为 `live-burst` 可连续执行 6 组快速切换。启动旧服务查询期间切换来源时，过期概览在排队或读取时取消；若所有管道实例正忙，客户端只在发送请求前有限等待，不重发可能已经生效的操作。独立核对本机稳定区间可用 `cargo run --release --locked -p rustwire-ipc --example verify_live -- --recent`。

**实机只读长测**：在已有服务的普通用户会话中运行。以下模式不截图、不记录进程名或端点，每秒强制绘制一次，每 5 分钟轮换流量、应用、主机、连接、网卡、事件。使用新的空目录，避免碰到日常偏好文件。字段 `render_us` 仅计 GPUI 帧构建用时，不是显示器上屏时间；进程内存和句柄需另外从 Windows 采样。

```powershell
$run = New-Item -ItemType Directory -Path (Join-Path .local ("live-" + [guid]::NewGuid()))
$env:RUSTWIRE_QA_DIR = $run.FullName
$env:RUSTWIRE_QA_VIEW = 'live-soak'
$env:RUSTWIRE_QA_DURATION = '1800' # 秒；10 至 259200
cargo run --release --locked --target-dir target/qa -p rustwire-ui --features ui-qa -- --library (Join-Path $run.FullName 'Library')
Import-Csv (Join-Path $run.FullName 'view.csv') | Group-Object page,online,query_error
```

以上 QA 环境变量只在启用 `ui-qa` 的构建生效。结束后关闭测试用 PowerShell。常规开发构建传 `--library` 只改变离线目录，服务可用时仍会连接本机，不可用于合成截图。

**隔离服务联调**：不需要安装或更新后台。使用上面 sample 生成的新合成目录，在独立进程内预载 320 秒合成流量，接入实际入队、数据库、命名管道与 GPUI 交互逻辑。替代的是 ETW 输入和 SCM 宿主，不代表已在真实后台验证这些功能。临时管道与正式管道不同，断开时不回退到正式管道。启用 QA 目录时禁止提权和对真实服务发送写操作。

```powershell
$run = New-Item -ItemType Directory -Path (Join-Path .local ("fixture-" + [guid]::NewGuid()))
$env:RUSTWIRE_QA_DIR = $run.FullName
$env:RUSTWIRE_QA_VIEW = 'service-fixture'
$env:RUSTWIRE_QA_SIZE = '1200x780'
cargo run --release --locked --target-dir target/qa -p rustwire-ui --features ui-qa -- --library .local/demo/Library
if ($LASTEXITCODE) { throw '测试程序退出异常' }
$checks = Get-Content (Join-Path $run.FullName 'tests.log') -ErrorAction Stop
if (($checks -match '^FAIL') -or ($checks -notcontains 'PASS close isolated handles and remove temporary history')) { throw '隔离联调未完成' }
$checks
```

要持续验证候选版写入器与界面，使用新的输出目录，将 `RUSTWIRE_QA_VIEW` 设为 `service-soak`，`RUSTWIRE_QA_DURATION` 设为持续秒数。使用同样的合成样本和独立管道，每秒生成两条合成流量记录，连接页使用合成端点。检查 `view.csv` 的提交延迟、排队、丢失和异常列，结束后 `shutdown.log` 应为 PASS。与连接本机服务的 `live-soak` 区别在于不会使用系统的 ETW 与 IP Helper 数据；两组同时运行的时间不得相加。

`service-cycle` 在同一隔离环境中每分钟轮换 12 个状态，另含离线来源、全量主机排行、固定游标和诊断页。每段初始两秒不计入稳定画面断言，检查 `unexpected` 和 `query_error`。与旧服务共用系统盘时，样本生成、构建和写入密集的存储试验分开执行，可设置 `$env:RUST_TEST_THREADS='1'`。

独立计时：`cargo run --release --locked -p rustwire-glasswire --example measure -- <历史库.sqlite>`。路径后附加 `--verify`，额外核对七个时间范围的曲线、应用与主机总量、双向反查和悬停前五；只输出汇总，不输出记录名称。真实资料只在本机使用独立副本，避免在共享日志里暴露命令行路径。大样本压测和验收口径见 [开发路线](docs/ROADMAP.md)。

### 发行构建

在上面的静态 CRT 编译完成后，计算同一目标目录下 `rustwire-service.exe` 的 SHA256，设置 `$env:RUSTWIRE_BUNDLE_SERVICE_SHA256` 为该值，再运行相同的静态构建命令。确认第二次生成的服务文件哈希未变化。桌面端仅允许从编译时绑定的同版本程序中显式启动服务管理；不绑定该变量的普通开发构建不展示提权入口。

先核对运行依赖版本与许可。将 [QUICKSTART.txt](docs/QUICKSTART.txt) 以 UTF-8 文本保存为 `快速开始.txt`，第三方许可文件命名为 `THIRD-PARTY-NOTICES.txt`。将三个二进制以 `RustWire.exe`、`RustWire-CLI.exe`、`RustWire-Service.exe` 命名，连同快速开始与第三方许可说明放入空白暂存目录。用 `cargo run --release --locked -p rustwire-package -- <暂存目录> <新文件.msi>` 打包。该工具只读取五个固定文件，使用 Windows 自带 MakeCab 和 Windows Installer API；单个 MSI 路径参数只做核验。附加整型测试版本只用于独立的 RustWireLifecycleCheck 产品，不能作正式安装包。

`cargo run --release --locked -p rustwire-storage --example soak -- 72` 以限速合成负载覆盖 72 个模拟小时、跨月、重开、概览和应用/主机对账，最后另行快进 8、92 天检查分层汇总。参数可取 1–96，**不能代替 72 小时实机稳定性验收**。命名管道和连接测试需普通 Windows 桌面会话，受限应用容器可能拒绝。

开发约定见 [AGENTS.md](AGENTS.md)。功能状态以路线中的完成项和实际测试结果为准。
