label!(
    service_required,
    "应用历史需要后台服务",
    "App history requires the service"
);
label!(
    windows_incomplete,
    "部分系统连接表暂不可用",
    "Some socket tables are unavailable"
);
label!(
    windows_no_rates,
    "IP Helper 快照 · 暂无逐连接速率，UDP 只显示本地绑定",
    "IP Helper snapshot · No rates. UDP shows local bindings only."
);
label!(
    windows_rates,
    "仅对能匹配进程实例和套接字的流量显示速率，未知不记为零",
    "Rates require a matching process and socket. Unknown is not zero."
);
label!(
    install_warning,
    "将安装或更新 RustWire 系统服务，启用开机采集。升级前会备份服务数据，重启服务时有短暂停录。",
    "Install or update the RustWire service to capture at startup. Updates back up data and briefly pause capture."
);
label!(
    uninstall_warning,
    "将停止并移除系统服务，停止新的应用采集。已采集的历史、备份和桌面端均保留。",
    "Stop and remove the service. Existing history, backups and the app will be kept."
);
label!(
    use_bundle,
    "请使用包含匹配服务程序的完整发行包",
    "Use a full distribution with a matching service"
);
label!(
    invalid_service,
    "服务程序校验失败，已取消操作",
    "Service verification failed. Operation cancelled."
);
label!(
    dev_cli,
    "开发构建请使用命令行手动管理",
    "Manage development builds from the command line"
);
label!(
    request_failed,
    "无法初始化系统请求",
    "Could not start the system request"
);
label!(
    no_process,
    "系统没有返回安装进程",
    "Windows returned no installer process"
);
label!(
    still_running,
    "操作仍在进行，请稍后检查服务状态",
    "Still working. Check service status later."
);
label!(
    operation_failed,
    "操作未成功，请检查服务权限、版本与可用空间",
    "Operation failed. Check permissions, version and disk space."
);
label!(not_executed, "未能执行服务操作", "Service operation failed");
label!(
    completed,
    "服务操作已完成，状态会自动刷新。",
    "Service operation finished. Status will refresh."
);
label!(
    waiting,
    "等待 Windows 确认或服务完成操作…",
    "Waiting for Windows or the service…"
);
label!(
    continue_confirm,
    "继续，打开系统确认",
    "Continue to Windows prompt"
);
label!(update, "更新后台服务", "Update service");
label!(repair, "安装 / 修复服务", "Install / Repair");
label!(uninstall, "卸载服务", "Uninstall");
label!(admin_required, "需管理员确认", "Admin approval");
label!(
    dev_instructions,
    "开发构建 · 服务安装和升级请使用命令行。",
    "Development build · Use the command line to install or update the service."
);
pub fn show_app() -> windows_sys::core::PCWSTR {
    if super::english() {
        windows_sys::core::w!("Show RustWire")
    } else {
        windows_sys::core::w!("显示 RustWire")
    }
}
pub fn quit_desktop() -> windows_sys::core::PCWSTR {
    if super::english() {
        windows_sys::core::w!("Quit RustWire (keep service running)")
    } else {
        windows_sys::core::w!("退出桌面端（不停止服务）")
    }
}
label!(
    new_events,
    "检测到新的网络事件，打开事件页查看。",
    "New network activity detected. Open Events for details."
);
label!(
    restore_window,
    "RustWire · 单击恢复窗口",
    "RustWire · Click to restore"
);
