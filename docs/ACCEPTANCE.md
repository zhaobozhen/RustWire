# Windows 本机验收

本页是复测步骤，不是通过记录。记录结果时附构建号、安装方式、Windows 版本、处理器与逻辑核心数、内存、时区、DPI、起止时刻和实际退出码。**不要提交本机数据库、联网记录、用户路径、截图或未脱敏日志。**

## 先区分三件事

- **桌面端能启动**：便携目录及当前用户 MSI 只提供界面、命令行工具和可选服务安装程序。桌面版本在窗口左下方。
- **后台在采集**：用安装用户、非提权 PowerShell 运行下方检查。SCM 显示 Running 不能代替采集和持久化验收。
- **候选程序已作为服务运行**：`--status` 中的 `service=` 要和待验收版本一致。运行新文件的 `--status` 仍可能读到旧服务。普通用户的 `--check` 使用独立临时目录，ETW 可能返回 MissingPrivilege，它不是在检查已安装服务是否有权限。

## 只读检查

从待验收程序目录执行，不附加管理员参数：

```powershell
Get-Service RustWire | Select-Object Status, StartType
Get-FileHash .\RustWire.exe, .\RustWire-Service.exe -Algorithm SHA256
.\RustWire-Service.exe --check-registration
.\RustWire-Service.exe --status
Start-Sleep -Seconds 5
.\RustWire-Service.exe --status
```

多个旧构建都可能报告 `service=0.3.0`。核对注册位置后，用下列命令对比安装目录和待验收包的服务文件，只记录是否一致。若无读取权限或文件不匹配，不能仅凭版本号判定新版已部署。另需确认当前服务进程已重新启动、首批已提交，事件和快照可用。

```powershell
$installed = Join-Path $env:ProgramFiles 'RustWire\RustWire-Service.exe'
$expected = Get-FileHash .\RustWire-Service.exe -Algorithm SHA256 -ErrorAction Stop
$actual = Get-FileHash $installed -Algorithm SHA256 -ErrorAction Stop
$actual.Hash -eq $expected.Hash
```

要求版本正确、`capture=Active`、`sequence` 递增、`store_error=false`。支持时核对 `committed_at` 递增；`lost`、`dropped`、`unsaved` 分别记录 ETW、入队和未写入的损失，不可相加解释为缺测秒数。若有持续积压、时钟回拨、重启或计数变化，记录间隔并查明原因。空闲时 `rows` 不一定增长，不能以此单独判定异常。

在开发仓库中还可以使用只读对账工具。它不安装服务、不创建套接字、不读取受保护目录，也不会输出应用名或端点。只验证已有的秒级历史，避开最近 90 秒可能迟到的记录。

```powershell
cargo test --locked -p rustwire-ipc --example verify_live
cargo run --release --locked -p rustwire-ipc --example verify_live -- --recent
cargo run --release --locked -p rustwire-ipc --example verify_live -- --session
cargo run --release --locked -p rustwire-ipc --example verify_live -- --utc-midnight
```

- `--recent` 取 10 分钟；`--short` 取 2 分钟。验证关窗持续记录时，先退出桌面和托盘，再等至少 210 秒运行短检查。
- `--session` 验证本次服务启动后的稳定区间，最多 24 小时；若已降精度或超过 64 页，缩短检查范围，不把部分页当作全量。
- `--utc-midnight` 取最近 UTC 零点前后各 300 秒。应在该边界至少 390 秒后执行，并且边界两侧已经有历史。它不替代本地自然月配额检查。
- 每次对账比较图形桶与完整分页、应用与主机、分段和 TCP/UDP 合计，并验证订阅继续推进。PASS 不代表没有缺测；另看 `observed`、`duration` 和 `gaps`。也不证明旧版本的 TCP 接收地址正确。

## 需要独立测试机或明确授权的项目

| 场景 | 操作与通过条件 |
| --- | --- |
| Windows 10/11 x64 | 分别从干净账户安装；检查启动、缩放、暗色、窄窗口、键盘和离线副本。验证桌面升级、卸载后回装与最终卸载，历史哈希不变，未主动安装服务时不应出现新服务。 |
| 首次安装或升级服务 | 只在指定机器、使用安装用户、手动确认 UAC。先保存原状态，核对空间与快照名额。检查服务启动及首批落盘。用隔离测试数据验证上版程序与对应历史回退，确保切换前数据仍可恢复。 |
| 冷启动 | 经许可手动关机再开机，停在登录界面至少 3 分钟，记录实际登录时刻。登录后核对系统启动、服务启动和覆盖时间，确认 GUI 启动前已有观测。未登录时没有业务流量并非失败。 |
| 休眠与唤醒 | 经许可手动休眠，恢复后检查缺测、时钟与连接重新归因。关机或休眠时间不能被画成持续的零速率。 |
| 多网卡、VPN、IPv4/IPv6 | 用已授权的网络和自有端点分别传输已知字节，核对方向、应用及端点。接口计数与应用计数分别统计；VPN 封装、回环和转发不可重复叠加。保持其他工具的跟踪会话不变。 |
| 72 小时稳定性 | 使用同一候选程序和服务、连续真实时钟。监测工作集、私有字节、CPU、句柄、代次和写入进度，比较同一页面、相近负载的多个时段。记录睡眠、断连和重启，不累计其他版本/并行会话/模拟时钟的时间。服务平均空闲 CPU 目标低于 0.5%，常态工作集低于 80 MiB，界面低于 200 MiB。 |

仅在获得授权后执行系统级步骤。不得为通过验收自动重启、改变用户网络、关闭第三方软件、跳过授权或清空真实库。正式签名、发布和推送另行确认。

## 对照升级前后的固定历史区间

先以普通用户运行 `cargo run --release --locked -p rustwire-ipc --example verify_live -- --baseline`，记录 `receipt` 行。仅适用于已有记录尚未超过 24 小时的库；更长的库请在升级前后都用相同的 `--fixed START END` 指定一段已稳定的秒级数据，UTC 秒、半开区间、不超过一天。避开自动降精度边界。

服务维护必须人工授权。重新启动后确认版本、自动启动状态，再用 `--fixed` 复核原时间段的收发字节、覆盖、缺测和应用数。新服务还检查受保护的回退点能否覆盖该区间。旧服务返回的 `unavailable` 不算回退点验证通过。旧版主机投影可能随升级变化，不能把主机数量相同作为数据无损的依据。

可对已安装服务单独执行只读 SCM 回归：

```powershell
cargo test --locked -p rustwire-service --bin rustwire-service read_installed_configuration_as_standard_user -- --ignored --nocapture
```

受控端点测试仅在明确允许产生少量本机测试流量时使用。将环境变量 `RUSTWIRE_TEST_LOCAL_IP` 设为**本机已分配的非回环地址**，执行 `cargo run --release --locked -p rustwire-ipc --example traffic_check -- --assert-peers`。两端都在本机，额外的小传输按发送者和接收者各自的地址及端口查回。TCP 与 UDP 各检查两组：对端为发送者时仅应有 512 字节接收，对端为接收者时仅应有 512 字节发送。核对退出码，不以命令能运行代替验证。测试不会恢复旧版已丢失的远端信息。

## Windows 采集性能与准确性专项

1. 优先用离线合成数据运行 rustwire-storage 的 history、rustwire-collector 的 etw::tests 及 rustwire-service 的 engine::tests 和 engine::rates::tests。核对迟到事件、回滚、跨月、部分覆盖、速率预热和尾批次。合成回调不等于 Windows 内核开销。
2. 新版 --status 增加本次服务会话的 batch_max_ms（含重试）、commit_max_ms（批内提交累计）、maintenance_max_ms（自动整理）、pending_max 和 busy_retries（累计次数）。分别记录，不把独立峰值相加，也不能仅靠一次 pending 非零推断网速下降。
3. 真实测试须单独授权，并优先使用独立测试机、隔离局域网和自有接收端。固定客户端、网卡、卸载配置、端点与负载，交替测试关闭和开启候选服务，至少五组配对，分别测空闲、持续吞吐、小包和多连接。同步记录整机 CPU、服务私有内存、吞吐、P99 RTT、抖动、丢包、重传及写入水位。先记录无服务时的自然波动；吞吐下降达到 1%、局域网 P99 增量达到 0.2 ms 或丢包重传异常时调查，噪声过大不能宣称通过。
4. 对比同一进程存活与退出后的身份、关闭前最后一批和重启后的稳定历史。VPN、代理、隧道及多网卡分开核对进程和接口方向，不相加，不猜测跨层重复关系。先前的 NT 路径和映射地址不会自动改写。

## 区分锁等待、提交长尾与排队

- 以安装账号重复查询配套服务的 --status。支持时查看 write=last、write=slowest、write=last_slow（最近一次至少 1000 ms 的批次）和 slow_batches。历史服务缺字段不等于零。以同一行的 at、ticks、saved 对齐，不把不同时间的独立峰值相除；尚未返回的提交不会刷新已完成批次。
- queue_ms 是最早样本等待写入的时间，remaining 是本批完成时后方积压；不把二者解释为丢失。lock_wait_ms 含忙处理等待和退避，commit_lock_ms 是其中落在 COMMIT 内的部分。busy_retries=0 不能排除短锁等待；commit_ms 减去 commit_lock_ms 也不等于物理盘刷盘耗时。
- 仅用临时合成库检查读锁释放后不重复执行写入、SQLite 页数上限导致的整批回滚、跨月对账及迟到告警。不要通过关闭同步、禁用写缓存刷新、填满卷、断电或停止真实服务来复现问题。
