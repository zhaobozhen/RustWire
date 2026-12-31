use std::fmt::Display;

label!(
    enable_recording,
    "请先在设置中开启本机记录",
    "Enable recording in Settings first"
);
label!(process, "进程", "Processes");
label!(
    stale,
    "已停止显示旧数据，下一次有效读数将重建基线",
    "Stale data hidden. The next valid sample will reset the baseline."
);
label!(
    paused_while_recording,
    "快照显示已暂停 · 本机仍在记录",
    "Display paused · Recording continues"
);
label!(frozen, "当前为暂停时的快照", "Snapshot at pause");
label!(
    recording,
    "正在记录连接流量",
    "Recording connection traffic"
);
label!(
    waiting_intervals,
    "nettop · 相邻读数不足，未知速率不计为零",
    "nettop · Waiting for comparable samples. Unknown rates are not zero."
);
label!(
    unrecorded,
    "仅实时查看，未开启记录",
    "Live only · Not recording"
);
label!(back_to_processes, "‹ 进程", "‹ Processes");
label!(gone, "该进程已不在快照中", "Process no longer in snapshot");
label!(
    nettop_invalid,
    "nettop 输出格式异常",
    "Unexpected nettop output"
);
label!(
    nettop_denied,
    "连接统计权限受限",
    "Access to connection stats denied"
);
label!(nettop_missing, "系统缺少 nettop", "nettop is missing");
label!(
    nettop_timeout,
    "连接快照超时，正在重试",
    "Snapshot timed out. Retrying…"
);
label!(
    nettop_too_large,
    "连接快照超出读取上限",
    "Snapshot too large"
);
label!(
    nettop_retry,
    "连接快照中断，正在重试",
    "Snapshot interrupted. Retrying…"
);
label!(interrupted, "观测中断", "Monitoring interrupted");
label!(
    unknown_start,
    "无法确认进程启动时间，不能按 PID 关联连接",
    "Cannot verify process start time. PID alone is insufficient."
);
label!(process_name, "进程名称", "Process");
label!(loading_processes, "正在读取进程…", "Loading processes…");
label!(no_processes, "没有匹配的进程", "No matching processes");
label!(
    process_hint,
    "按进程汇总速率 · 单击进程查看连接",
    "Rates by process · Click to see connections"
);
label!(path_missing, "路径不可用", "Path unavailable");
label!(stopped, "已停止", "Stopped");
label!(adapter_sample, "网卡读数", "Adapter readings");
label!(
    recording_cadence,
    "记录期间每秒采样",
    "Every second while recording"
);
label!(
    connections_only,
    "仅打开连接页时读取",
    "Only while Connections is open"
);
label!(history, "本机历史", "Local history");
label!(current_session, "本次记录", "This recording");
label!(home_missing, "找不到用户主目录", "Home folder not found");
pub fn source(kind: rustwire_core::observation::TrafficKind) -> &'static str {
    use rustwire_core::observation::TrafficKind;
    match kind {
        TrafficKind::External => super::choose("外部连接", "External"),
        TrafficKind::Loopback => super::choose("本机回环", "Loopback"),
        TrafficKind::Unknown => super::choose("远端未知", "Unknown peer"),
    }
}

pub fn source_hint(kind: rustwire_core::observation::TrafficKind) -> &'static str {
    use rustwire_core::observation::TrafficKind;
    match kind {
        TrafficKind::External => super::choose(
            "有明确远端的非回环连接，包含局域网和互联网。点此切换流量类别。",
            "Non-loopback traffic with a known peer, including LAN and Internet. Click to switch categories.",
        ),
        TrafficKind::Loopback => super::choose(
            "本机内部的回环通信，单独统计。点此切换流量类别。",
            "Loopback traffic on this device, counted separately. Click to switch categories.",
        ),
        TrafficKind::Unknown => super::choose(
            "系统未提供可确认的远端地址。点此切换流量类别。",
            "No confirmed peer address. Click to switch categories.",
        ),
    }
}
label!(denied, "网卡统计权限受限", "Access to adapter stats denied");
label!(
    retry,
    "网卡读数不可用，正在重试",
    "Adapter readings unavailable. Retrying…"
);
label!(recording_off, "已停止记录", "Recording stopped");
label!(recording_on, "正在记录", "Recording");
label!(read_only, "只读跟随", "Read-only");
label!(
    peer_hint,
    "另一实例正在记录。此处只读跟随，请在记录窗口或菜单栏中停止。",
    "Another window is recording. Stop from that window or the menu bar."
);
label!(sample_limit, "采样范围", "Sampling");
label!(
    snapshot_limit,
    "每秒采样，部分短连接可能遗漏",
    "Every second. Short connections may be missed."
);
label!(selection_gaps, "当前选区", "Selection");
label!(baseline, "正在建立本机采样基线…", "Establishing baseline…");
label!(waiting, "等待新的本机快照…", "Waiting for a new snapshot…");
label!(start_monitor, "开启观测", "Start monitoring");
label!(stop_monitor, "停止观测", "Stop monitoring");
label!(
    stopped_hint,
    "网卡和连接采样已停止。仍可导入、查询和导出离线历史。",
    "Adapter and socket sampling stopped. Offline import, queries and export remain available."
);
label!(
    recording_hint,
    "开启后，每秒在本机保存可核对的收发量、应用路径、远端 IP 和端口。默认关窗即停。",
    "Save bytes, app paths, remote IPs and ports locally every second. Closing the window stops recording by default."
);
label!(keep_recording, "关窗继续记录", "Record with window closed");
label!(
    keep_hint,
    "仅本次有效。关窗后可从菜单栏重开窗口或停止记录，退出应用即停。",
    "This session only. Reopen or stop from the menu bar. Quitting stops recording."
);
label!(background, "后台记录中", "Recording in background");
label!(
    menu_failure,
    "未能创建菜单栏入口，关闭窗口将停止记录。",
    "Menu bar unavailable. Closing the window will stop recording."
);
label!(open, "打开 RustWire", "Open RustWire");
label!(
    recorder_activity,
    "RustWire 本机连接记录",
    "RustWire local connections"
);
label!(menu_starting, "采样中", "Sampling");
label!(
    menu_warning,
    "RustWire · 记录中断",
    "RustWire · Recording interrupted"
);
label!(dismiss, "关闭提示", "Dismiss");
label!(
    menu_live,
    "RustWire · 后台记录中",
    "RustWire · Recording in background"
);
label!(
    no_current_rate,
    "外部连接 · 暂无可比读数",
    "External · No comparable samples"
);
pub fn menu_rates(down: impl Display, up: impl Display) -> String {
    if super::english() {
        format!("External    ↓ {down}    ↑ {up}")
    } else {
        format!("外部连接    ↓ {down}    ↑ {up}")
    }
}
label!(stop_recording, "停止记录", "Stop recording");
label!(start_recording, "开始记录", "Start recording");
label!(view_connections, "查看连接", "Connections");
label!(view_adapters, "查看网卡", "Adapters");
label!(no_extension, "无需系统扩展", "No system extension needed");

pub fn problem(problem: rustwire_service::recording::Problem) -> &'static str {
    use rustwire_service::recording::Problem;
    match problem {
        Problem::ReadHistory => super::choose("无法读取本机观测库", "Cannot read local history"),
        Problem::Start => super::choose("无法启动记录线程", "Could not start recording thread"),
        Problem::WorkerStopped => super::choose("观测线程已停止", "Monitor thread stopped"),
        Problem::OpenHistory => super::choose(
            "无法独占观测库，请检查其他记录窗口和目录权限",
            "Cannot lock history. Check other recording windows and folder permissions.",
        ),
        Problem::TooShort => super::choose(
            "观测间隔过短，等待下次采样",
            "Sampling interval too short. Waiting…",
        ),
        Problem::ClockRollback => super::choose(
            "时钟回拨，正在等待新的观测区间",
            "Clock moved backwards. Waiting…",
        ),
        Problem::Write => super::choose(
            "写入失败，请检查磁盘空间和观测库状态",
            "Write failed. Check disk space and history.",
        ),
        Problem::Gap => super::choose(
            "采样间断，正在重新建立基线",
            "Sampling interrupted. Resetting baseline…",
        ),
        Problem::Permission => {
            super::choose("连接统计权限受限", "Access to connection stats denied")
        }
        Problem::InvalidFormat => super::choose("连接统计格式异常", "Unexpected connection stats"),
        Problem::Timeout => super::choose(
            "连接统计超时，正在重试",
            "Connection stats timed out. Retrying…",
        ),
        Problem::Interrupted => super::choose(
            "连接统计中断，正在重试",
            "Connection stats interrupted. Retrying…",
        ),
    }
}

pub fn processes(count: impl Display) -> String {
    if super::english() {
        format!("Processes  {count}")
    } else {
        format!("进程  {count}")
    }
}

pub fn valid(count: impl Display, total: impl Display) -> String {
    if super::english() {
        format!("{count} / {total} valid")
    } else {
        format!("{count} / {total} 有效")
    }
}

pub fn session_totals(writes: impl Display, interruptions: impl Display) -> String {
    if super::english() {
        format!("{writes} saved · {interruptions} interruptions")
    } else {
        format!("已写入 {writes} 段 · 中断 {interruptions} 次")
    }
}

pub fn observed(kind: impl Display) -> String {
    if super::english() {
        format!("macOS nettop snapshot deltas · {kind}")
    } else {
        format!("macOS nettop 快照差值 · {kind}")
    }
}

pub fn missing(count: usize) -> String {
    if super::english() {
        format!("{count} gaps")
    } else {
        format!("缺测 {count} 段")
    }
}
