pub const SERVICE_REQUIRED: &str = "应用历史需要后台服务";
pub const WINDOWS_INCOMPLETE: &str = "部分系统连接表暂不可用";
pub const WINDOWS_NO_RATES: &str = "IP Helper 快照 · 暂无逐连接速率，UDP 只显示本地绑定";
pub const WINDOWS_RATES: &str = "仅对能匹配进程实例和套接字的流量显示速率，未知不记为零";
pub const INSTALL_WARNING: &str =
    "将安装或更新 RustWire 系统服务，启用开机采集。升级前会备份服务数据，重启服务时有短暂停录。";
pub const ROLLBACK_WARNING: &str = "将恢复上版程序与它最后使用的历史。当前记录另存快照，不会合并；旧版可能无法查看新快照。缺少匹配的回退点时不会切换。";
pub const UNINSTALL_WARNING: &str =
    "将停止并移除系统服务，停止新的应用采集。已采集的历史、备份和桌面端均保留。";
pub const USE_BUNDLE: &str = "请使用包含匹配服务程序的完整发行包";
pub const INVALID_SERVICE: &str = "服务程序校验失败，已取消操作";
pub const DEV_CLI: &str = "开发构建请使用命令行手动管理";
pub const REQUEST_FAILED: &str = "无法初始化系统请求";
pub const NO_PROCESS: &str = "系统没有返回安装进程";
pub const STILL_RUNNING: &str = "操作仍在进行，请稍后检查服务状态";
pub const OPERATION_FAILED: &str = "操作未成功，请检查服务权限、版本与可用空间";
pub const NOT_EXECUTED: &str = "未能执行服务操作";
pub const COMPLETED: &str = "服务操作已完成，状态会自动刷新。";
pub const WAITING: &str = "等待 Windows 确认或服务完成操作…";
pub const CONTINUE_CONFIRM: &str = "继续，打开系统确认";
pub const UPDATE: &str = "更新后台服务";
pub const REPAIR: &str = "安装 / 修复服务";
pub const ROLLBACK: &str = "回退版本";
pub const UNINSTALL: &str = "卸载服务";
pub const ADMIN_REQUIRED: &str = "需管理员确认";
pub const DEV_INSTRUCTIONS: &str = "开发构建 · 服务安装和升级请使用命令行。";
pub const SHOW_APP: windows_sys::core::PCWSTR = windows_sys::core::w!("显示 RustWire");
pub const QUIT_DESKTOP: windows_sys::core::PCWSTR =
    windows_sys::core::w!("退出桌面端（不停止服务）");
pub const NEW_EVENTS: &str = "检测到新的网络事件，打开事件页查看。";
pub const RESTORE_WINDOW: &str = "RustWire · 单击恢复窗口";
