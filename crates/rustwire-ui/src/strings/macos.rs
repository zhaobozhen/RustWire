use std::fmt::Display;

pub const ENABLE_RECORDING: &str = "请先在设置中开启本机记录";
pub const PROCESS: &str = "进程";
pub const STALE: &str = "已停止显示旧数据，下一次有效读数将重建基线";
pub const PAUSED_WHILE_RECORDING: &str = "快照显示已暂停 · 本机仍在记录";
pub const FROZEN: &str = "当前为暂停时的快照";
pub const RECORDING: &str = "正在记录连接流量";
pub const WAITING_INTERVALS: &str = "nettop · 相邻读数不足，未知速率不计为零";
pub const UNRECORDED: &str = "仅实时查看，未开启记录";
pub const BACK_TO_PROCESSES: &str = "‹ 进程";
pub const GONE: &str = "该进程已不在快照中";
pub const NETTOP_INVALID: &str = "nettop 输出格式异常";
pub const NETTOP_DENIED: &str = "连接统计权限受限";
pub const NETTOP_MISSING: &str = "系统缺少 nettop";
pub const NETTOP_TIMEOUT: &str = "连接快照超时，正在重试";
pub const NETTOP_TOO_LARGE: &str = "连接快照超出读取上限";
pub const NETTOP_RETRY: &str = "连接快照中断，正在重试";
pub const INTERRUPTED: &str = "观测中断";
pub const UNKNOWN_START: &str = "无法确认进程启动时间，不能按 PID 关联连接";
pub const PROCESS_NAME: &str = "进程名称";
pub const LOADING_PROCESSES: &str = "正在读取进程…";
pub const NO_PROCESSES: &str = "没有匹配的进程";
pub const PROCESS_HINT: &str = "进程速率来自 nettop 汇总 · 单击查看该进程的连接";
pub const PATH_MISSING: &str = "路径不可用";
pub const STOPPED: &str = "已停止";
pub const ADAPTER_SAMPLE: &str = "网卡读数";
pub const RECORDING_CADENCE: &str = "记录期间每秒采样";
pub const CONNECTIONS_ONLY: &str = "仅打开连接页时读取";
pub const HISTORY: &str = "本机历史";
pub const CURRENT_SESSION: &str = "本次记录";
pub const HOME_MISSING: &str = "找不到用户主目录";
pub fn source(kind: rustwire_core::observation::TrafficKind) -> &'static str {
    use rustwire_core::observation::TrafficKind;
    match kind {
        TrafficKind::External => "外部连接",
        TrafficKind::Loopback => "本机回环",
        TrafficKind::Unknown => "远端未知",
    }
}

pub fn source_hint(kind: rustwire_core::observation::TrafficKind) -> &'static str {
    use rustwire_core::observation::TrafficKind;
    match kind {
        TrafficKind::External => "有明确远端的非回环连接，包含局域网和互联网。点此切换数据来源。",
        TrafficKind::Loopback => "本机内部的回环通信，单独统计。点此切换数据来源。",
        TrafficKind::Unknown => "系统未提供可确认的远端地址。点此切换数据来源。",
    }
}
pub const DENIED: &str = "网卡统计权限受限";
pub const RETRY: &str = "网卡读数不可用，正在重试";
pub const RECORDING_OFF: &str = "已停止记录";
pub const RECORDING_ON: &str = "正在记录";
pub const READ_ONLY: &str = "只读跟随";
pub const PEER_HINT: &str =
    "另一个 RustWire 窗口正在记录。此处只读显示最新数据，请从原窗口停止记录。";
pub const SAMPLE_LIMIT: &str = "采样范围";
pub const SNAPSHOT_LIMIT: &str = "每秒采样，部分短连接可能遗漏";
pub const SELECTION_GAPS: &str = "当前选区";
pub const BASELINE: &str = "正在建立本机采样基线…";
pub const WAITING: &str = "等待新的本机快照…";
pub const START_MONITOR: &str = "开启观测";
pub const STOP_MONITOR: &str = "停止观测";
pub const STOPPED_HINT: &str = "网卡和连接采样已停止。仍可导入、查询和导出离线历史。";
pub const RECORDING_HINT: &str = "记录开启时，每秒采样本机连接，将可核对的字节差、应用路径、远端 IP 与端口保存在本机。关闭窗口停止写入。";
pub const STOP_RECORDING: &str = "停止记录";
pub const START_RECORDING: &str = "开始记录";
pub const VIEW_CONNECTIONS: &str = "查看连接";
pub const VIEW_ADAPTERS: &str = "查看网卡";
pub const NO_EXTENSION: &str = "无需系统扩展";

pub fn problem(problem: rustwire_service::recording::Problem) -> &'static str {
    use rustwire_service::recording::Problem;
    match problem {
        Problem::ReadHistory => "无法读取本机观测库",
        Problem::Start => "无法启动记录线程",
        Problem::WorkerStopped => "观测线程已停止",
        Problem::OpenHistory => "无法独占观测库，请检查其他记录窗口和目录权限",
        Problem::TooShort => "观测间隔过短，等待下次采样",
        Problem::ClockRollback => "时钟回拨，正在等待新的观测区间",
        Problem::Write => "写入失败，请检查磁盘空间和观测库状态",
        Problem::Gap => "采样间断，正在重新建立基线",
        Problem::Permission => "连接统计权限受限",
        Problem::InvalidFormat => "连接统计格式异常",
        Problem::Timeout => "连接统计超时，正在重试",
        Problem::Interrupted => "连接统计中断，正在重试",
    }
}

pub fn processes(count: impl Display) -> String {
    format!("进程  {count}")
}

pub fn valid(count: impl Display, total: impl Display) -> String {
    format!("{count} / {total} 有效")
}

pub fn session_totals(writes: impl Display, interruptions: impl Display) -> String {
    format!("已写入 {writes} 段 · 中断 {interruptions} 次")
}

pub fn observed(kind: impl Display) -> String {
    format!("macOS nettop 快照差值 · {kind}")
}

pub fn missing(count: usize) -> String {
    format!("缺测 {count} 段")
}
