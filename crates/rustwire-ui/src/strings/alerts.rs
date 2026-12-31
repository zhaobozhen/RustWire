label!(
    not_supported,
    "服务不支持事件查询",
    "This service cannot query events"
);
label!(local_total, "本机合计", "Device total");
label!(monthly_total, "本月合计", "This month");
label!(
    session_saved,
    "本次桌面事件规则已保存",
    "Rules saved for this session"
);
label!(
    service_saved,
    "服务已保存事件规则",
    "Rules saved by the service"
);
label!(
    save_failed,
    "规则未保存，请确认服务可用后重试",
    "Could not save rules. Check the service and retry."
);
label!(
    legacy_search_only,
    "此旧事件仅可按名称筛选列表",
    "This older event supports filtering by name only."
);
label!(rules, "事件规则", "Event rules");
label!(
    active_service,
    "本机服务持续记录",
    "Recorded by the service"
);
label!(
    active_desktop,
    "桌面端运行期间记录",
    "Recorded while the app is open"
);
label!(first_connection, "首次联网", "First use");
label!(once_per_app, "每个应用只记录一次", "Once per app");
label!(new_host, "新主机", "New host");
label!(
    first_remote_ip,
    "首次观察到的远端 IP",
    "First sighting of a remote IP"
);
label!(spike, "流量突增", "Traffic spike");
label!(
    spike_hint,
    "收发速率超过阈值后，10 分钟内不重复提示",
    "Notify at most once every 10 min above the rate limit"
);
label!(quota, "月度配额", "Monthly cap");
label!(
    quota_hint,
    "按本地自然月累计应用用量，不等同于运营商账单",
    "App traffic by local month, not your ISP bill"
);
label!(threshold, "阈值 MB/s", "Limit MB/s");
label!(package_size, "套餐 GB", "Cap GB");
label!(tray_notifications, "托盘提醒", "Tray alerts");
label!(
    privacy,
    "仅通知新事件，不在通知中显示地址或路径",
    "New events only. No addresses or paths in notifications."
);
label!(save_rules, "保存规则", "Save rules");
label!(
    unavailable,
    "当前采集方式不支持事件提醒",
    "Alerts unavailable in this mode"
);
label!(
    no_snapshot_alerts,
    "连接快照和导入历史不会触发提醒。可在连接页查看当前网络活动。",
    "Snapshots and imports do not trigger alerts. See Connections for live activity."
);
label!(open_settings, "查看观测设置", "Monitor settings");
label!(open_connections, "查看连接", "Connections");
label!(
    start_service,
    "启动本机采集服务后查看事件",
    "Start the service to see events"
);
label!(empty, "暂无此类事件", "No events of this type");
label!(month_to_date, "月度累计", "Month to date");
label!(
    no_replay,
    "只记录本机采集产生的事件，不回放导入历史。",
    "Only locally captured events appear here. Imports are not replayed."
);
label!(
    service_feed,
    "服务记录 · 单击事件回到发生时段，导入数据不会触发通知。",
    "Service events · Click to view that time. Imports do not trigger alerts."
);
label!(
    legacy_udp_only,
    "兼容模式 · 仅本次桌面会话；旧服务的新主机只统计 UDP。",
    "Legacy mode · This session only. New hosts are tracked for UDP only."
);
label!(
    legacy_session,
    "兼容模式 · 仅本次桌面会话，升级服务后可持续记录。",
    "Legacy mode · This session only. Update the service for continuous logging."
);
label!(month_usage, "本月用量", "Monthly usage");
label!(quota_disabled, "配额提醒已关闭", "Cap alerts off");

pub fn kind(value: rustwire_core::Kind) -> &'static str {
    use rustwire_core::Kind;
    match value {
        Kind::App => first_connection(),
        Kind::Host => new_host(),
        Kind::Spike => spike(),
        Kind::Quota => quota(),
    }
}
