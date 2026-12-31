# RustWire

RustWire 是一款本地网络流量监控与历史分析工具。选中曲线上的流量峰值，就能查看当时有哪些应用在收发数据，再追到远端 IP、端口和协议。即使应用已经退出，也能查询采集期间保留下来的记录。

**当前开发版本 `0.3.0` · Windows x64 可从源码构建 · macOS（Apple Silicon）支持离线查看、无扩展实时观测和可选关窗记录**。项目采用 Rust 2024、GPUI / GPUI Kit 和 SQLite。默认仅本机，离线使用无需云账户。仅在用户主动启用发布后向自选存储写入加密历史，不采集通信内容，不主动联网补查域名。

[macOS 快速开始](docs/MAC_QUICKSTART.txt) · [Windows 快速开始](docs/QUICKSTART.txt) · [双端路线与验收记录](docs/ROADMAP.md) · [界面设计](docs/DESIGN.md) · [Windows 实机复测](docs/ACCEPTANCE.md) · [开发约定](AGENTS.md)

## 平台状态

| 平台 | 目前可以做什么 | 仍需验证或实现 |
| --- | --- | --- |
| Windows x64 | 查看 GlassWire 历史、网卡和连接。可选服务负责按应用持续采集、事件和本机历史 | 既有验证以 Windows 11 为主。当前版本升级、Windows 10、未登录启动和同版本连续 72 小时仍需实测 |
| macOS（Apple Silicon） | 原生 Metal 窗口、GlassWire 离线查询与导入、网卡速率、进程与连接快照、可选本机记录、应用图标与反查、CSV 导出 | 每秒快照会遗漏短连接。默认关窗即停，可选择在应用驻留期间继续。Network Extension 持续采集、签名和公证尚未完成 |

两端共用时间轴、搜索、排行、反查、统计与历史查询。系统采集、权限、进程间通信、窗口集成和安装包按平台实现。**当前没有已签名的公开发行包。** 所有开发版本保持 `0.x.x`，只有项目负责人明确同意后才可进入 `1.0.0`。

两端主窗口最小为 800×480 逻辑像素。图标、标题和搜索框按整个窗口宽度居中。采集状态、事件未读提示和图例使用圆点。「设置 → 外观」可选择浅色、深色或跟随系统。深色使用近黑背景和炭灰面板，下载和上传仍分别用蓝色和青绿色表示。

**设置 → 开机自启** 默认关闭。开启后在当前用户登录时启动桌面端，不会安装服务、改变服务启动方式或自动开始记录。重新打开设置时会读取系统登记状态。自动启动不沿用临时的 `--library` 等命令行参数。

- Windows 使用当前用户的 [Run 登录项](https://learn.microsoft.com/en-us/windows/win32/setupapi/run-and-runonce-registry-keys)，通过 `--tray` 启动并收起到托盘；托盘不可用时显示窗口。手动打开仍显示主窗口。请在固定位置启用，移动或卸载前先关闭；同名项指向其他程序时不会覆盖。若已被系统禁用，请在 Windows 的「启动应用」中核对。
- macOS 13 及以上的 RustWire.app 使用 [SMAppService](https://developer.apple.com/documentation/servicemanagement/smappservice/mainapp)。若系统要求批准，请到「系统设置 → 通用 → 登录项」确认。直接运行裸二进制、旧系统或签名不满足系统要求时可能无法注册。

品牌图标通过 [Pictogram](https://github.com/tdymel/pictogram) 按需引用 Lobe Icons 和 Simple Icons。远端排行、详情与地图弹窗使用内嵌的 [flag-icons 4:3 SVG 旗帜](https://github.com/lipis/flag-icons/tree/v7.10.0/flags/4x3)，统一以小圆角显示。旗帜离线可用，不依赖系统 Emoji 字体。见[图标与地图许可](docs/IP_GEOLOCATION.txt)。

**设置 → 导入 GlassWire 历史**：选择静态备份，预检后确认导入。导入记录和 RustWire 本机记录出现在同一条时间轴，选择「全部」即可跨时段查看曲线、排行和详情，无需切换来源。已有导入批次无需重导。

以可读取的 RustWire 历史起点为界，只采用在此之前完整结束的导入时间桶。例如本机从 10:03 开始记录，10:00–10:10 的导入桶整桶不计，10:03 后的采集空档也不回填。多个备份按结束时间从晚到早依次向前补充，不叠加同一时段。没有本机历史时仍可离线查看导入数据。

**连接 → 地图 → 延迟** 默认开启，单击可隐藏。弧线在数字处断开，不加底色。数字是当前筛选中同一地区已测 TCP 连接的往返延迟中位数，不是单程耗时。悬停或单击地区标记，可查看各连接的读数。绿色低于 80 ms，黄色 80–199 ms，红色从 200 ms 起。线路密集时放不下的读数只在弹窗显示。

延迟随连接快照更新，暂停时冻结。Windows 只读现有 [TCP Fine RTT](https://learn.microsoft.com/en-us/windows/win32/api/tcpestats/ns-tcpestats-tcp_estats_fine_rtt_rod_v0)，macOS 尝试读取 [nettop](https://keith.github.io/xcode-man-pages/nettop.1.html) 的 `rtt_avg` 毫秒值。UDP、未建立的 TCP、无有效样本或实时快照过期时不显示数字。不主动 Ping，不开启系统统计，不写入历史库。

## 在 macOS 上使用

需要 macOS、Rust 1.101.0（稳定版）和 Xcode（本项目启用 GPUI 的 `runtime_shaders` 在运行时编译 Metal 着色器，不要求预先下载 Xcode Metal Toolchain）。无需安装服务、系统扩展、关闭 SIP 或开启管理员权限；离线历史断网可用，实时快照只需系统自带的 `/usr/bin/nettop`。

在终端进入仓库根目录执行：

```sh
# 直接运行桌面端（默认历史目录：~/Library/Application Support/RustWire/Library）
cargo run --release --locked -p rustwire-ui

# 打开窗口并立即开始记录真实流量
cargo run --release --locked -p rustwire-ui -- --record

# 构建后可指定独立目录，也可用 --processes 直接查看进程排行
cargo build --release --locked -p rustwire-ui -p rustwire-glasswire
./target/release/rustwire-desktop --library /path/to/Library --processes
```

### 查看当前流量

- **网卡（⌘6）**每秒从系统 `IFMIB_IFALLDATA` 的 64 位收发计数器计算速率，分别列出物理网卡、回环、隧道和虚拟接口。单击网卡后整行以直角底色高亮，最近 60 秒的曲线和速率刻度随之切换。第一次读取及计数器重置后显示未知。
- **连接（⌘4）**在后台运行 `nettop -n` 获取 TCP、UDP 快照，禁用名称解析。切到「进程」看速率排行，单击进程或按 Enter 查看它当前的连接，Esc 返回。身份、套接字、计数或时间间隔无法核实时，速率显示未知。空格暂停画面刷新。窄窗口优先显示远端和速率，单击连接可查看完整端点。按速率排序时，未知值始终排在已知值之后。
- **连接 → 地图**将当前筛选后的公网连接按国家或地区汇总。蓝色箭头表示下载，青绿色箭头表示上传。无可核对速率或收发均为零时只画灰线。地图跟随浅深色外观。悬停地区标记预览连接，单击固定弹窗，Esc 先关闭弹窗。滚动查看更多应用、远端 IP、端口、协议和已知速率。点连接行进入列表详情。方向键切换地区，空格暂停，Esc 取消选择或返回列表。也可用 `--map` 直接打开。
- **地图位置与日照**以本机时区的参考坐标为起点，可点「设置起点」后在地图上手动指定，仅当前窗口有效。远端使用 DB-IP 估算和 [Natural Earth](https://www.naturalearthdata.com/) 标注点，不能据此确定设备位置或实际网络路径。地图的晨昏线按 UTC 每分钟更新。底部「已定位」可查看未绘制的局域网、回环、无远端等连接数。地图只展示最多 32 条主要地区路线及选中项，其他地区仍可通过标记和方向键查看。
- **应用图标**从本机确认的可执行文件或外层 `.app` 读取。列表、详情、反查筛选栏和曲线悬停排行复用内存缓存。辅助进程可以共用主应用图标，流量仍按原始路径区分。缺少路径或图标时保留通用符号。导入的 GlassWire 记录仅使用备份里的图标。
- **远端（⌘3）**按 IP 排行。识别到服务时，首行显示品牌 SVG、服务名和原始 IP，下方保留原始候选域名。未识别的域名仍照常显示；没有域名时（包括 macOS 的 `nettop -n` 快照）显示「无域名」。在远端搜索服务名，或输入 `host:YouTube` 查找包括 `googlevideo.com` 在内的匹配地址。单击看其他候选及可用的公司、类别。标记只根据当前候选离线匹配，不代表身份认证或实际访问，不按品牌合并流量，不改写历史及导出字段。启动参数 `--hosts` 可直接打开远端页。
- **地址标签**：「远端」、实时连接和地图的连接弹窗会标出「公共 DNS」和「时间同步」（紧凑时为 DNS、NTP）。搜索 `DNS`、`公共 DNS` 或 `NTP` 可同时匹配标签，连接页支持组合搜索，如 `dns tcp :853`。详情和悬停提示显示提供商。仅按[内置地址清单](crates/rustwire-ui/src/endpoints.rs)精确匹配远端 IP，不凭端口、网段或域名判断实际协议；未记录域名时仍显示「无域名」。
- **地区**列保留本地化名称和 SVG 旗帜。私有地址、链路本地地址和 IPv6 本地唯一地址显示「局域网」，回环、共享、特殊及未知地址单独标识。归属地由内置的 [DB-IP IP to Country Lite](https://db-ip.com/db/download/ip-to-country-lite) 离线估算，使用 [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/) 许可。不发送地址，不推断实际物理位置。
- **图表**默认平滑连续采样段，保留峰值并在缺测处断开。「设置 → 图表曲线」可预览两种线形，选择「原始」可查看未平滑的线条。悬停、选区、排行和 CSV 均使用原始数据。
- **排行**的占比条用蓝色表示下载、青绿色表示上传。条长与右侧百分比都相对于当前统计范围的收发合计。按名称搜索不会改变分母。窄窗会优先保留数字列。
- RustWire 的图标为深色点阵上的群青色放大镜。界面使用系统字体，容器使用 G2 连续圆角。「界面动效」默认跟随系统的减弱动态效果偏好，也可以单独关闭。页面和面板使用非线性过渡，实时数值、拖动和悬停读数直接更新。
- 下载、上传数字在低频变化时会短暂由虚转实，连续扫过曲线时立即跟手。点底部的记录状态可查看采样限制、写入和缺测详情。

### 记录和查询本机历史

1. 点「设置（⌘,）→ 实时观测 → 开始记录」，也可在启动时传 `--record`。首帧建立基线，后续可比的快照产生记录。普通启动只读已有历史。
2. 用「历史（⌘1）」「应用（⌘2）」「远端（⌘3）」查看时间轴和排行。单击应用看详情，双击反查远端地址。有本机记录时，双击连接或选中后按 Enter 可按路径、协议和可确认的远端查看最近一小时的记录。
3. 在设置中切换「外部连接」「本机回环」「远端未知」。导入历史只接在默认的外部连接时间轴之前，回环和远端未知仍单列。网卡和进程汇总不会再加到连接差值上。区间合计只包含已确认的字节，无可比快照时保留空档。
4. 默认关窗停止写入。想让 RustWire 驻留时继续记录，在开始前或记录中勾选「关窗继续记录」。菜单栏会显示波形图标，可查看外部连接的已知速率、重开窗口或停止记录。勾选开关本身不会启动记录，也不会注册登录项。
5. 「停止记录」「停止观测」和 ⌘Q 都会结束本次记录并清除开关。点击 Dock 图标只会打开窗口，已有的后台记录沿用同一线程。历史仍可查询和导出。只暂停跟随、查看选区或切换页面不会停止写入。

同一个 Mac 历史库同一时间只允许一个记录实例。已开启观测的第二个窗口会显示「只读跟随」，读取原窗口确认写入的最新区间。暂停、选区和查看导入批次只影响自己的画面。请在原窗口或菜单栏停止记录，其他窗口不会接管写入。若要同时运行彼此独立的记录，需使用不同的 `--library` 目录。

默认目录是 `~/Library/Application Support/RustWire/Library`。可执行文件旁已有 `Library` 时优先使用便携目录，`--library <目录>` 可单独指定。Mac 本机数据位于其中的 `Observations/intervals.sqlite`，由单个后台线程写入。保存实际采样时间、相邻计数的收发字节差、应用路径、远端 IP、端口和协议，不保存通信内容。容量上限为 131072 个数据库页（4 KiB 页时约 512 MiB），写入失败会停止记录并提示，不自动删除旧记录。请勿分享含私人数据的目录。

**采样边界**　每秒一次的快照会漏掉短连接。进程汇总、连接差值和网卡读数的统计口径不同。快照记录只覆盖记录线程运行期间的可比区间，不作计费依据，不触发配额、突增或逐流事件。系统工具不可用时仍能查询已保存的数据。

### 导入离线历史

在「设置 → 导入 GlassWire 历史」或用 ⌘O 选择**已停止写入**的完整备份目录（含 `glasswire.db` 和 `stats/`）。也可以把目录或独立 `.sqlite` 批次拖进窗口。⌘F 搜索，⌘I 展开详情，⌘B 调整导航，⌘L 聚焦图表，⌘G 按应用分组，⌘⇧T 切换置顶。

### 在 macOS 上打包 `.app` 与 DMG

用内置 `rustwire-package` 工具生成原生应用包与 DMG。输入包括 Release 二进制目录、输出位置、快速开始模板和第三方许可文件。应用包只允许桌面程序、图标、Info.plist 和两份说明文件。拒绝覆盖已有产物，不自动签名或公证。

```sh
cargo build --release --locked -p rustwire-ui -p rustwire-package
mkdir -p dist
# 准备 UTF-8 的第三方许可说明文件。目标路径需尚不存在。
cargo run --release --locked -p rustwire-package -- \
  --macos-app ./target/release dist/RustWire.app docs/MAC_QUICKSTART.txt /path/to/THIRD-PARTY-NOTICES.txt
cargo run --release --locked -p rustwire-package -- \
  --macos-dmg ./target/release dist/RustWire.dmg docs/MAC_QUICKSTART.txt /path/to/THIRD-PARTY-NOTICES.txt
```

打包器检查 arm64 架构、主程序哈希和 `Info.plist`。DMG 经 `hdiutil verify` 后只读挂载，核对根目录、`/Applications` 链接、应用目录清单及各文件 SHA256，卸载成功后才写到目标位置。启动验证单独进行，打包器不会执行输入程序。移除 `RustWire.app` 后，用户数据目录中的历史默认保留。

- 默认产物仅供本地开发，未做 Developer ID 签名或公证。`--adhoc-sign` 仅供明确授权的隔离测试使用。
- 当前 `.app` / DMG **不包含系统扩展或持续采集后台**，因此不涉及 Network Extension 的安装与授权。

## 在 Windows 上开始使用

**关闭窗口不会退出桌面端。** 点右上角 ×、按 Alt+F4 或点收起按钮，RustWire 会隐藏到系统托盘，保留当前页面和筛选。单击托盘图标可恢复原窗口；要彻底退出桌面端，右键托盘图标选择「退出桌面端（不停止服务）」。如果系统托盘不可用，关闭窗口仍会退出，避免进程隐藏后无法找回。

有本地构建包时，完整解压 ZIP 到可写目录，运行 `RustWire.exe`。也可用 MSI 为当前用户安装桌面端，从开始菜单启动。只有源码时，按下方开发说明构建并运行 `target\release\rustwire-desktop.exe`。

> **已装旧候选版 MSI 的用户**：本次版本回到 `0.3.0`，低于此前的 `0.99.3`。请先退出并卸载旧 MSI 桌面端，再安装本版，或使用独立便携目录。无需卸载后台或删除历史库。早期也有同名 `0.3.0` 服务，事件和快照功能以实际连接的后台能力为准。

| 使用场景 | 操作 | 权限 |
| --- | --- | --- |
| 查看 GlassWire 历史 | 拖入静态备份目录，或按 `Ctrl+O` 导入 | 普通用户 |
| 查看当前连接或网卡速率 | 按 `Ctrl+4` 或 `Ctrl+6` | 基本视图无需服务 |
| 退出桌面端后继续记录应用流量 | 在配套发行构建的「设置 → 本机监控」安装服务 | 安装或维护服务时手动确认 UAC |
| 查看逐连接速率、DNS 候选、持久事件和快照 | 使用配套服务，点击左下角采集状态检查版本与写入进度 | 日常查询无需提权 |

默认历史目录为 `%LOCALAPPDATA%\RustWire\Library`。程序旁已有 `Library` 时优先使用便携库。开发时可用 `--library <目录>` 指定离线库，这不会隔离已安装的本机服务。不要分享已导入私人数据的程序目录。

### 从流量峰值追到应用

1. 打开「流量」。默认显示最近五分钟，点「全部」或按 `0` 查看包括导入数据的完整历史。
2. 悬停查看时间桶内用量前五名，单击固定时间点，拖选峰值所在区间。应用和主机排行会同步更新。用滚轮缩放、Shift 拖动平移、双击查看全部、右键返回最近区间。
   拖动下方概览条中的滑块平移时间范围，拖动左右边缘调整跨度。拖动时主图和时间刻度即时预览，上一份排行淡显。松开后按落点查询准确用量和排行；粗粒度记录仍对齐完整时间桶。
3. 单击应用或远端所在行的任意位置查看详情，再次单击取消选中。双击应用反查远端地址，双击远端地址反查应用。搜索支持名称、路径、IP、域名、`app:`、`host:`、`:443` 和 `#6`。普通关键词只筛选列表，端口和协议可限定统计范围。 列表内容超出可视区时，右侧常显滚动条。拖动滑块连续滚动，单击轨道跳转。分页排行只在当前页内滚动，主列表和详情面板可独立操作。
4. 按 `Esc` 取消选区或反查，`End` 回到最新五分钟。暂停跟随只影响画面，后台仍可写入。

「自定义」按系统本地时间选择。仅填日期时包含结束日，精确到秒时不包含结束时刻。夏令时重复时刻可输入带时差的 ISO 时间。日历色条表示实际覆盖时长。历史已降精度时按可确认的时间桶统计，空档与零流量分开显示，网卡字节不与应用字节相加，回环另计。

| 快捷键 | 功能 |
| --- | --- |
| `Ctrl+1` 至 `Ctrl+6` | 依次切换历史、应用、主机、连接、事件和网卡 |
| `Ctrl+F` / `Ctrl+I` / `Ctrl+B` / `Ctrl+,` | 搜索、详情、导航、设置 |
| `Ctrl+L` / 方向键 / `Enter` | 聚焦图表、移动时间点或行、反查 |
| `+` / `-` / `0` | 放大、缩小、查看全部 |
| `Ctrl+G` / 空格 | 连接页按应用分组、暂停刷新 |
| `Ctrl+Shift+T` | 切换窗口置顶 |

在 macOS 上把表中的 `Ctrl` 替换为 `⌘`（例如 `⌘1`–`⌘6`、`⌘Shift+T`），连接页快捷键提示也会随平台显示对应符号。

### 连接、域名与事件

「连接」支持按 TCP、UDP、监听、已建立、`pid:1234`、`:443` 组合筛选。双击或按 Enter 查看同一应用最近一小时的历史。可确认远端时同时限定地址、协议和端口。UDP 绑定和监听不推断远端，进程创建时间或端点不匹配时不显示速率。已消失的连接会标为快照。

应用身份按完整路径匹配，同名程序和复用的 PID 不应混在一起。Windows 本机图标只取已验证的运行中窗口，离线图标只取备份。DNS 仅展示与地址和时间相关的候选，GlassWire 域名映射来自整份备份，两者都不能证明某次连接实际访问了哪个域名。

「事件」记录首次联网、新主机、速率突增和月度配额。突增按单应用每秒收发总和判断，冷却十分钟，配额按本地自然月计算。可分别关闭规则，托盘提示默认关闭。导入不回放旧事件，旧服务兼容模式只观察当前桌面会话。

远端搜索 `DNS` 匹配公共 DNS 标签或名称本身，不匹配「系统 DNS」说明文字。Windows 备用网卡采样在切换来源或长时间中断后先显示缺测，再按实际间隔计算速率。

品牌和标签搜索、混合排行以及 CSV 导出复用同一次聚合结果。更新配套 Windows 后台后，可通过短期只读快照翻页；快照失效时普通翻页重新查询，跨版本的导出中止后需重试。

## 历史同步（可选）

发布确认后的存储探测可取消；进入保存阶段后不能撤回。已发布的导入文件意外缺失时暂停本次发布，请先恢复文件；主动撤销请用导入管理，不要直接移动数据库。

在 **设置 → 历史同步** 可直接选择 **Cloudflare R2、Google Drive、Amazon S3**，也可使用同步文件夹、HTTPS WebDAV 或自定义 S3。Google Drive 使用系统浏览器登录，仅申请应用数据目录权限；未预置 Google 桌面 OAuth 客户端时，先在本机导入客户端 JSON。每个本机库一次连接一个目标，不需要 RustWire 云账号。未配置不发起同步请求。详见[使用与恢复、存储权限及限制](docs/HISTORY_SYNC.md)。

1. 第一台设备选择「新建同步库」，使用专用空目录或空前缀，设置别名。生成恢复密钥，另存到同步目录之外后粘贴复核。验证会创建并移除随机探测对象，并创建加密库。
2. 连接成功仍是只读。点击「发布本机历史」并确认后才会发送历史，包括导入后已生效的部分。本机记录优先，不按软件来源分模式。Windows 系统服务可能记录其他用户流量，请先确认分享范围；需要报告 `sync_export=1` 能力的配套后台，不能只看版本号。
3. 其他设备用「连接已有库」及同一恢复密钥连接，点击设备或底栏设备选择器查看。换机不会覆盖旧机。设备间不累计，远端只读，切回实时连接、事件、网卡或设置会回到本机。已缓存区间可离线查看。
4. 桌面应用运行或驻留时约每 15 分钟同步，也可立即同步、暂停或断开。文件夹成功仅表示本地写入。断开不清空远端；清理、撤销或恢复会影响下次发布的可见历史，旧密文不会自动删除。

## 导入、导出与恢复

### GlassWire 数据准备

选择**已经停止写入的完整备份目录**，包括 `glasswire.db` 和同级 `stats/` 下的统计分片。若有同名 `-wal` / `-shm` 一起保留。不要移动、清理或覆盖仍在使用的数据库。仅有主库不能还原流量。参考 [GlassWire 备份说明](https://www.glasswire.com/userguide/)。

备份、转换后的历史、日志与含应用或主机的截图均可能包含敏感信息。请勿提交到仓库或附在公开问题中。RustWire 不导入授权、账号、防火墙设置，未开启历史发布时不发送记录。不要分享恢复密钥或包含它的剪贴板记录。

### 命令行预检、离线导入和校验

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

- **导入批次**在导入入口内可另存、撤销或恢复，不修改原备份和本机库。排行按可核实的完整 Windows 路径或 IP 合并，不以不同库中的相同 ID 或同名程序认定同一应用。端口和关联对象明细按来源列出。CSV 导出全部筛选页，包含来源、UTC 边界和原始字节；跨库合并行不填写单一应用 ID。导出不会覆盖已有文件。
- **本机服务库**由服务独占写入。「设置 → 数据管理」清理的是选区内所有应用的完整时间桶，与搜索无关。清理与恢复先保留原库，再切换到校验后的副本。恢复不会合并两段历史。
- **服务快照**最多保留 12 份，受保护的回退点不能手动删除。快照只在本机，不能替代异地备份。取消操作或断开连接后重新检查状态，禁止手动清理服务目录。大型操作可能造成积压，完成后检查缺测提示。

## Windows 后台维护

MSI 只安装当前用户的桌面端及配套文件。后台服务独立安装到 `%ProgramFiles%\RustWire`，数据存放于 `%ProgramData%\RustWire`。服务开机自动启动，退出桌面端不会停止采集。收起到托盘本身不会安装服务或开启采集。

在配套程序目录用普通用户 PowerShell 检查服务。旧维护程序查询注册信息若返回 1783，请使用含 SCM 修正的完整配套构建，避免单独替换服务文件。

```powershell
.\RustWire-Service.exe --check-registration
.\RustWire-Service.exe --status
```

注册检查只核对路径与启动类型。确认后台版本要查看 `service=` 和写入进度。诊断摘要只复制到剪贴板。ETW 事件丢失、队列溢出、最终未写入和等待写入分别为 `lost`、`dropped`、`unsaved`、`pending`，不可相加当作缺测秒数。旧后台缺少的字段显示「未提供」。

- **兼容旧库**。0.2.0 的 TCP 接收端点可能指向本机，保留字节并将远端标为未归因。自 0.2.1 起修正方向。仅更新桌面端不会改变旧服务的采集方式。
- **更新后台服务**。配套构建只在已连接的服务比随包版本旧时显示更新按钮，不联网查版本。两个同名 `0.3.0` 按事件游标区分：缺少该字段的是旧构建，游标为 0 已支持事件。启用本机历史发布后，同版本但缺少 `sync_export` 能力的配套旧后台也会提供更新入口；发布前需要用户另行确认服务升级。服务断开时保留「安装 / 修复服务」，不据此判断版本。
- **升级与回退**。使用原安装账户，预留一份完整历史库的可用空间和一个快照名额。升级在已校验副本上启动新版本。桌面端不提供回退按钮；命令行回退只切换到已配对的上版程序和历史，当前数据另留快照。操作期间避免关机。
- **卸载**。要停止采集，先在「设置 → 本机监控」卸载服务，再从 Windows 已安装应用卸载桌面端。两者均保留数据。回退桌面端时先卸载新版，再安装旧版。手动管理服务的 `--install`、`--rollback` 和 `--uninstall` 均需管理员确认。

## GitHub Actions

[Build, test and package](https://github.com/zhaobozhen/RustWire/actions/workflows/ci.yml) 在推送到 `main` 和提交 PR 时运行 Windows x64 MSVC 与 macOS Apple Silicon 的格式、Clippy、测试和 Release 编译。两端分别检查默认与全部特性，Release 使用默认特性。

正式打包默认启用 `google_drive`。先在仓库 Actions Secrets 里配置同一 Google **桌面应用**的 `RUSTWIRE_GOOGLE_CLIENT_ID` 和 `RUSTWIRE_GOOGLE_CLIENT_SECRET`，从 `main` 手动运行。仅打包步骤接收这两个值；脚本检查暂存的桌面程序，缺项或没有打入时停止。桌面凭据可从安装包提取，不能使用服务端凭据。仅需手动导入客户端的开发包可取消该选项或指定 `-f google_drive=false`。`BUILD-INFO.txt` 的 `google-drive=bundled` 或 `manual` 标明结果。

手动打包时，打开该工作流，点 **Run workflow**，选择分支，`platform` 选 `both`、`windows` 或 `macos`。也可执行 `gh workflow run ci.yml --ref main -f platform=both`。测试通过后，在该次运行的 **Artifacts** 下载对应平台的产物，保留 14 天。不会创建标签或发布 GitHub Release。

| 平台 | Release 产物 |
| --- | --- |
| Windows x64 | 静态 CRT 便携 ZIP 和当前用户 MSI，桌面端绑定随包服务 SHA256 |
| macOS arm64 | 保留应用执行权限的 ZIP 和经只读挂载核验的 DMG |

解开 Actions 外层归档后，先核对 `BUILD-INFO.txt` 中的提交，再用 `SHA256SUMS.txt` 校验内层文件。打包脚本只写入新建的 `dist/ci`，从锁定的运行依赖、[补充署名](docs/CRATE_NOTICES.txt)和[地图数据许可](docs/IP_GEOLOCATION.txt)生成声明。详情见[脚本](.github/scripts/package.ps1)。这些构建未做发布者签名和公证，公开分发前仍需复核依赖许可和签名。

### 发布者签名

校验清单用于核对文件，不能证明发布者身份。当前流程不接触签名凭据。

- Windows 的 [SignPath Foundation](https://signpath.org/terms) 面向符合条件的开源项目。Microsoft Store 可为通过认证的 MSIX 代签，直接提交 EXE 或 MSI 仍需[自行签名](https://learn.microsoft.com/en-us/windows/apps/package-and-deploy/code-signing-options)。以后接入签名时应先签服务，再将签后哈希绑定到桌面端，签桌面端和 CLI，最后组装并签 MSI、重算校验清单。
- macOS 在商店外分发通常使用 [Developer ID Application](https://developer.apple.com/help/glossary/developer-id-certificate/) 和[公证](https://developer.apple.com/documentation/security/notarizing-macos-software-before-distribution)。符合条件的机构可申请[会费减免](https://developer.apple.com/help/account/membership/fee-waivers/)。临时签名无法提供受信任的发布者身份。以后应让 ZIP 和 DMG 复用同一个已签名、经公证的应用包，并相应调整文件白名单。

## 从源码构建与验证

Windows 完整构建需要 Windows 10/11 x64、稳定版 Rust MSVC 工具链、Visual Studio C++ Build Tools 和 Windows SDK。以下命令同样适用于原生 macOS（`rustwire-service` 在 Mac 上提供应用内记录线程，不安装系统服务；`rustwire-package` 在 Mac 上编译上述 macOS 打包工具，Windows 下仍是原 MSI 工具）：

```powershell
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo build --workspace --release --locked
```

工作区默认使用随 `rusqlite` 构建的 SQLite。若交叉检查时临时设置了 `LIBSQLITE3_SYS_USE_PKG_CONFIG`，请将它限制在该条命令或子 Shell 中。它会影响后续 macOS 构建的 SQLite 选择，系统 SQLite 在 WAL 恢复测试中可能保留 `-shm`。不要删除源库的伴随文件。

Windows 既有验收使用 Rust 1.101.0。Windows 便携构建在独立 PowerShell 会话设置 `$env:CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS='-C target-feature=+crt-static'`，再运行 `cargo build --workspace --release --locked --target x86_64-pc-windows-msvc`。Windows 分发只取三个程序、快速开始说明、第三方声明、校验清单和**空** Library 目录，禁止递归打包已使用的数据目录。

在 macOS 上还可以用合成样本运行进程内输入回归与 Metal 截图（只对 `ui-qa` 构建和 `sample` 生成的合成目录生效，截图默认使用浅色，设置 `RUSTWIRE_QA_DARK=1` 使用深色）：

```sh
cargo run --release --locked -p rustwire-glasswire --example sample -- .local/macos-demo
cargo build --release --locked --target-dir target/qa -p rustwire-ui --features ui-qa
mkdir -p .local/qa-mac
RUSTWIRE_QA_DIR="$PWD/.local/qa-mac" RUSTWIRE_QA_VIEW=inputs RUSTWIRE_QA_SIZE=1200x780 \
  ./target/qa/release/rustwire-desktop --library "$PWD/.local/macos-demo/Library"
cat .local/qa-mac/tests.log
```

用 `cargo run --release --locked -p rustwire-collector --example macos_observe -- 45` 在本机回环上核对双向 TCP、UDP 与网卡计数。请将这种受控传输与日常记录分开。界面回归另有以下模式。

- 两端可用 `dashboard` 同时检查采集状态、未读圆点和居中搜索框，用 `events` 检查无搜索框的标题，用 `connections-loading` 检查连接加载态。
- `ui-qa` 使用 `--endpoints` 合成样本时，设置 `RUSTWIRE_QA_SCROLL=1`，用 `all`、`apps`、`endpoints`、`nics-many`、`connections`、`events`、`settings`、`endpoint-host`、`conn-detail`、`rules` 测试滚动，查看 `scroll.log`。窗口要足够矮以使内容溢出，例如 `rules` 用 900×480，`conn-detail` 用 900×670，设置和排行详情用 960×680。`world-many` 另在 `tests.log` 核对地图浮窗内的拖动和滚轮。
- `mac-processes`、`mac-sockets`、`mac-adapters` 和 `mac-fault` 使用合成数据，可检查布局、键盘和错误提示。`mac-start`、`mac-keep`、`mac-health`、`mac-loading`、`mac-stopped`、`mac-events` 补充初次打开、关窗开关、诊断、加载、停止和事件不可用状态。`mac-views` 验证三种视图的切换和键盘返回。
- `world`、`world-focus`、`world-keys`、`world-empty`、`world-fault`、`world-static`、`world-paused` 和 `world-motion` 只在合成库上验证连接地图。`world-rtt-off`、`world-stale` 分别检查关闭延迟和过期时的显示。`world-hover`、`world-popup`、`world-theme` 与 `world-many` 覆盖浮窗、主题切换及长列表。`world-motion` 设 `RUSTWIRE_QA_FRAMES=1` 可以导出 6 秒的定时回放。真实 `live-mac` 只检查筛选后的连接数和地图分类、暂停与返回，不截图。
- 在 `sample` 命令的输出目录后追加 `--regions`，用 `regions`、`region-detail` 和 `region-search` 核对不同地址、国旗、域名副标题、搜索命中、明细及收发量对账。地址只用作合成输入，不发起网络请求。
- 使用 `--endpoints` 合成样本，配合 `endpoints`、`endpoint-host`、`endpoint-search`、`endpoint-connections` 和 `endpoint-detail` 场景复测用途标签、详情、搜索及未收录的 53 端口反例。
- `cloud-setup`、`cloud-dav`、`cloud-s3`、`cloud-r2`、`cloud-aws`、`cloud-google` 检查历史同步表单；`cloud-devices`、`cloud-view` 在截图夹具的临时目录创建两个独立配置并校验加密往返。Windows 的 `service-cloud` 另通过隔离管道验证本机区间，只允许 `sample` 生成的合成库。`cargo test -p rustwire-sync --locked` 的 Google OAuth / Drive、WebDAV、S3 夹具仅监听本机临时回环端口。
- 改用 `--brands` 和 `brands`、`brand-detail`、`brand-search` 场景检查品牌、无域名和服务名搜索。内置的[服务清单](crates/rustwire-ui/assets/services/catalog.txt)只取审阅过的后缀和精确主机（`=`），不沿用路由规则的关键词、正则和第三方共享域。新增服务指定图标引用（如 `lobe:google:color`、`lobe:openai:mono` 或 `simple:github:181717`）和域名规则即可，编译会检查图标常量，无需复制 SVG。
- 维护者可按[来源和许可](docs/IP_GEOLOCATION.txt)准备 V2Fly、CompaniesDB 两份归档，运行 `pwsh .github/scripts/service-assets.ps1 -Archives <目录>` 校验规则并生成公司资料。用 `pwsh .github/scripts/flag-assets.ps1 -Archive <flag-icons-7.10.0.tgz>` 从校验过的归档重建单个 `flags.json.gz`。构建时在内存中解压旗帜并核对地区码；正常构建无需上述归档，依赖已缓存时支持 `--locked --offline`。
- `motion` 在合成库中逐帧核对导航、图表高度、详情面板、日期选择器、反向切换和减弱动态效果。默认只保存代表帧，设 `RUSTWIRE_QA_FRAMES=1` 可导出 30 帧/秒的完整回放。使用固定时间点，不能当作实机帧率测试。
- `navigator` 在合成库中连续移动概览滑块 30 次，核对拖动中的主图、离开滑轨后松手、两端缩放以及快速切换时间范围。Windows 的 `service-navigator` 用隔离模拟服务执行同样的检查，需使用只含合成标记和空 Library 的样本目录。拖动中画面见 `held.png`，断言与耗时见 `tests.log`。
- `readouts` 用同一合成窗口交替比较 120 组数字动效帧和静态帧的构建时间，覆盖相同读数、快速移动和关闭动画。仅计时 GPUI 帧构建，不含截图保存和显示器上屏。
- `mac-icons` 使用合成进程和当前 QA 包自带的 RustWire 图标。将上面的 `--macos-app` 输入改成 `./target/qa/release` 并另选空输出，再从包内的 `Contents/MacOS/rustwire-desktop` 运行。该场景禁止读取桌面上其他应用的图标。
- `live-mac` 在上面的合成库窗口中读取真实网卡和连接，验证图标、暂停、恢复与停止后的离线查询。
- `live-mac-record` 要求 `--library` 指向系统临时目录下尚未创建的 `Library`。它实际写入短时私人观测记录，验证排行、反查、图标和停止后的读取。请使用测试后会回收的临时目录。
- `live-mac-background` 与记录测试使用相同的空临时目录限制。检查 ⌘W 关窗、无窗口提交、菜单重开、停止、普通关窗、Dock 重开及退出。只操作测试进程，不保存窗口截图。
- `live-mac-peer` 验证只读跟随。先在系统临时目录下创建以 `rustwire-pair-` 开头的独立目录，在其中用 `--library <临时目录>/Library --record` 启动写入实例。首个区间提交后，用同一库启动 QA 读取实例。看到 QA 报告目录中的 `reader-ready` 标记时正常退出测试写入实例，核对最后一次提交和停止状态。
- 所有 `live-mac` 场景都禁止截图。只记录断言结果和测试同步标记。使用完毕后回收临时观测库。

<details>
<summary>Windows 隔离验证、实机长测和对账命令</summary>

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

**统一历史验证**：`service-history` 在 Windows 隔离服务与合成库中核对应用、远端和反查。若要从空库测导入、撤销与恢复，使用新建的 `historycycle/Library`，只把 `sample` 生成的 `backup/` 和 `synthetic-fixture.txt` 复制到 `historycycle/`，不复制已生成的批次。真实服务的 `live-mixed` 只用获准的临时批次副本，保持 `Library/glasswire-<指纹>.sqlite` 布局，不复制旧设置。在 Library 的上级目录创建 `qa-copy.txt`，写入 `RustWire disposable QA copy`。该模式不截图、不修改服务库。

改为 `live-burst` 可连续执行 6 组时间范围快速切换，检查过期查询不会覆盖最新选择。若所有管道实例正忙，客户端只在发送请求前有限等待，不重发可能已经生效的操作。独立核对本机稳定区间可用 `cargo run --release --locked -p rustwire-ipc --example verify_live -- --recent`。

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

`cargo run --release --locked -p rustwire-storage --example soak -- 72` 以限速合成负载覆盖 72 个模拟小时、跨月、重开、概览和应用/主机对账，最后另行快进 8、92 天检查分层汇总。参数可取 1–96，**不能代替 72 小时实机稳定性验收**。命名管道和连接测试需普通 Windows 桌面会话，受限应用容器可能拒绝。

</details>

<details>
<summary>Windows 本地打包与安装包核验</summary>

在上面的静态 CRT 编译完成后，计算同一目标目录下 `rustwire-service.exe` 的 SHA256，设置 `$env:RUSTWIRE_BUNDLE_SERVICE_SHA256` 为该值，再运行相同的静态构建命令。确认第二次生成的服务文件哈希未变化。桌面端仅允许从编译时绑定的同版本程序中显式启动服务管理；不绑定该变量的普通开发构建不展示提权入口。

先核对运行依赖版本与许可。将 [QUICKSTART.txt](docs/QUICKSTART.txt) 以 UTF-8 文本保存为 `快速开始.txt`，将 [离线 IP 地区数据许可](docs/IP_GEOLOCATION.txt) 追加到第三方声明，文件命名为 `THIRD-PARTY-NOTICES.txt`。将三个二进制以 `RustWire.exe`、`RustWire-CLI.exe`、`RustWire-Service.exe` 命名，连同快速开始与第三方许可说明放入空白暂存目录。用 `cargo run --release --locked -p rustwire-package -- <暂存目录> <新文件.msi>` 打包。该工具只读取五个固定文件，使用 Windows 自带 MakeCab 和 Windows Installer API；单个 MSI 路径参数只做核验。附加整型测试版本只用于独立的 RustWireLifecycleCheck 产品，不能作正式安装包。

</details>

功能参考 [GlassWire](https://www.glasswire.com/features/)，交互参考 [Argus](https://github.com/Ray-lea/Argus)。界面与采集独立实现。
