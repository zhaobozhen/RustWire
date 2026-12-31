use std::fmt::Display;

label!(live, "实时", "Live");
label!(waiting, "等待采样", "Waiting");
label!(disconnected, "断开", "Offline");
label!(retry, "重试", "Retry");
label!(latest, "回到最新", "Latest");
label!(
    follow_hint,
    "暂停跟随 / 回到最新，后台采集不受影响",
    "Pause or follow latest. Background capture continues."
);
label!(minimize_tray, "收起到系统托盘", "Minimize to tray");
label!(toggle_theme, "切换浅色与深色", "Toggle light and dark mode");
label!(no_observation, "暂无观测数据", "No data yet");
label!(loading_library, "正在读取历史库…", "Loading history…");
label!(processing_backup, "正在处理备份…", "Processing backup…");
label!(health, "查看本机监控诊断", "View diagnostics");
label!(
    delayed,
    "刷新受阻 · 保留上次结果",
    "Refresh delayed · Showing previous data"
);
label!(
    legacy_rx,
    "旧版 TCP 接收未归因",
    "Legacy TCP downloads unattributed"
);
label!(querying, "正在查询…", "Loading…");
label!(aligned, "已对齐到原始时间桶", "Aligned to source intervals");
label!(no_library, "未载入历史库", "No history loaded");
label!(local_time, "本地时间", "Local time");
label!(local_only, "仅本机", "Local only");
label!(observation_settings, "打开观测设置", "Monitor settings");
label!(
    loading_history,
    "正在读取本机历史…",
    "Reading local history…"
);
label!(
    single_drop,
    "一次请选择一个 GlassWire 备份目录或数据库文件。",
    "Select one GlassWire backup folder or database at a time."
);
label!(
    search,
    "搜索应用、IP、域名或 :端口",
    "Search apps, IPs, domains or :port"
);
label!(
    preferences_error,
    "设置未保存，目录不可写",
    "Settings not saved. Folder is read-only."
);
label!(topmost_error, "置顶失败，请重试", "Pinning failed. Retry.");
label!(
    follow_offline,
    "本机服务未连接，无法跟随最新记录。",
    "Service disconnected. Cannot follow live data."
);

pub fn clear_scope(name: impl Display) -> String {
    if super::english() {
        format!("{name} · Clear filter")
    } else {
        format!("{name} · 取消筛选")
    }
}

pub fn bytes(quantity: impl Display) -> String {
    if super::english() {
        format!("{quantity} bytes")
    } else {
        format!("{quantity} 字节")
    }
}

pub fn toggle_curve(summary: impl Display) -> String {
    if super::english() {
        format!("{summary} · Click to switch charts")
    } else {
        format!("{summary} · 点击切换曲线")
    }
}

pub fn gaps(count: impl Display) -> String {
    if super::english() {
        format!("{count} gaps")
    } else {
        format!("当前缺测 {count} 段")
    }
}

pub fn uptime(time: impl Display) -> String {
    if super::english() {
        format!("Up {time}")
    } else {
        format!("运行 {time}")
    }
}

pub fn written(count: impl Display) -> String {
    if super::english() {
        format!("{count} saved")
    } else {
        format!("写入 {count}")
    }
}

pub fn unsaved(count: impl Display) -> String {
    if super::english() {
        format!("{count} unsaved")
    } else {
        format!("未写入 {count} 批")
    }
}

pub fn queued(count: impl Display) -> String {
    if super::english() {
        format!("{count} pending")
    } else {
        format!("待写 {count} 批")
    }
}

pub fn dropped(events: impl Display, batches: impl Display) -> String {
    if super::english() {
        format!("Lost {events} events / {batches} batches")
    } else {
        format!("服务累计丢失 {events} 事件 / {batches} 批")
    }
}

pub fn resolution(seconds: impl Display) -> String {
    if super::english() {
        format!("Resolution ≤ {seconds}s")
    } else {
        format!("最粗粒度 {seconds} 秒")
    }
}

pub fn directory_error(error: impl Display) -> String {
    if super::english() {
        format!("Cannot open data folder: {error}")
    } else {
        format!("无法打开数据目录：{error}")
    }
}

pub fn query_error(error: impl Display) -> String {
    if super::english() {
        let message = error.to_string();
        let detail = match message.as_str() {
            "尚未采集到流量" => "No traffic captured yet",
            "区间内没有记录" | "当前范围没有本机记录" => "No data in this range",
            "无效查询范围" | "所选时间范围无效" => "Invalid time range",
            "对象过多，请缩小范围" => "Too many rows. Select a shorter range.",
            "已暂停，仅可查看已下载的历史" => {
                "Sync paused. Only downloaded data is available."
            }
            "此区间尚未下载或存储不可用" => {
                "Range not downloaded or storage unavailable."
            }
            "历史块与清单不匹配" | "历史对账未通过" | "对象校验失败" => {
                "History verification failed"
            }
            "服务查询未完成，请核对范围或缩短时间后重试" => {
                "Check the selected range or try a shorter one."
            }
            "同步授权已改变，请重新打开应用" => {
                "Authorization changed. Reopen RustWire."
            }
            _ => &message,
        };
        format!("Query failed: {detail}")
    } else {
        format!("无法查询：{error}")
    }
}
