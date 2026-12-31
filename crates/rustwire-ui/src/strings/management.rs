use std::fmt::Display;

label!(extension, "输出文件类型不正确", "Wrong output file type");
label!(
    exists,
    "目标已存在，不会覆盖",
    "Destination exists. Not overwriting."
);
label!(
    no_target_dir,
    "目标目录不存在",
    "Destination folder not found"
);
label!(start_utc, "起始 UTC 秒", "Start UTC (s)");
label!(end_utc, "结束 UTC 秒（不含）", "End UTC (s, exclusive)");
label!(source, "来源", "Source");
label!(dimension, "维度", "Dimension");
label!(name, "名称", "Name");
label!(app_id, "应用 ID", "App ID");
label!(detail, "详情", "Details");
label!(rx_bytes, "下载字节", "Bytes received");
label!(tx_bytes, "上传字节", "Bytes sent");
// Keep the existing CSV dimension stable when a navigation label changes.
label!(csv_hosts, "主机", "Host");
label!(cancelled, "导出已取消", "Export cancelled");
label!(row_count, "清单行数不一致", "Row count mismatch");
label!(invalid, "校验未通过", "Verification failed");
label!(batch_invalid, "批次校验失败", "Batch verification failed");
label!(
    choose_range,
    "请先选择有记录的区间",
    "Select a range with recorded data first"
);
label!(
    copy_saved,
    "历史副本已保存并重新校验",
    "History copy saved and verified"
);
label!(checking_copy, "正在校验历史副本", "Verifying history copy");
label!(
    withdrawn,
    "该批次已撤销，请从列表恢复",
    "Batch withdrawn. Restore it from the list."
);
label!(restored, "历史库已恢复", "History restored");
label!(
    range_changed,
    "选区已变化，请重新确认本机记录范围。",
    "Selection changed. Confirm the range again."
);
label!(
    incompatible,
    "服务响应不兼容",
    "Incompatible service response"
);
label!(title, "数据管理", "Data management");
label!(
    legacy,
    "当前服务仅支持查询；升级服务后可管理本机快照。",
    "This service supports queries only. Update to manage snapshots."
);
label!(
    start_service,
    "启动新版服务后可管理本机快照。",
    "Start the updated service to manage snapshots."
);
label!(
    backup_prompt,
    "为本机采集库创建独立快照。",
    "Create a separate snapshot of local history."
);
label!(
    switch_prompt,
    "切换到这份快照？当前数据将作为另一份快照保留，不会与恢复数据相加。",
    "Switch to this snapshot? Current data will be kept separately, not merged."
);
label!(
    remove_prompt,
    "永久删除这份备份？此操作不能撤销，不影响当前采集库。",
    "Permanently delete this backup? This cannot be undone. Current history is unaffected."
);
label!(backup, "备份本机库", "Back up history");
label!(clean, "清理所选区间", "Clear selection");
label!(
    description,
    "本机快照由服务保存在受保护目录。清理只移除完整时间桶；切换前自动保留原库。",
    "The service protects local snapshots. Clearing removes whole intervals only. A snapshot is taken before switching."
);
label!(manual_backup, "手动备份", "Manual backup");
label!(remove, "移除备份", "Delete backup");
label!(working, "正在处理文件…", "Processing files…");

pub fn exported(count: impl Display) -> String {
    if super::english() {
        format!("Exported {count} rows")
    } else {
        format!("已导出 {count} 项")
    }
}

pub fn export_failed(error: impl Display) -> String {
    if super::english() {
        format!("Export failed: {error}")
    } else {
        format!("导出未完成：{error}")
    }
}

pub fn backup_failed(error: impl Display) -> String {
    if super::english() {
        format!("Backup failed: {error}")
    } else {
        format!("备份未完成：{error}")
    }
}

pub fn recovery_failed(error: impl Display) -> String {
    if super::english() {
        format!("Restore failed: {error}")
    } else {
        format!("未恢复：{error}")
    }
}

pub fn clean_prompt(start: impl Display, end: impl Display) -> String {
    if super::english() {
        format!(
            "Clear whole intervals from {start} to {end}? A snapshot will be kept. GlassWire is unaffected."
        )
    } else {
        format!("清理 {start} 至 {end} 的完整时间桶？会保留清理前的快照，不影响 GlassWire。")
    }
}

pub fn confirm(action: impl Display) -> String {
    if super::english() {
        format!("Confirm: {action}")
    } else {
        format!("确认{action}")
    }
}

pub fn before(reason: impl Display) -> String {
    if super::english() {
        format!("Before {reason}")
    } else {
        format!("{reason}前")
    }
}
