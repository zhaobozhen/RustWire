use std::fmt::Display;

label!(
    choose_directory,
    "选择 GlassWire 备份目录",
    "Choose GlassWire backup folder"
);
label!(
    choose_database,
    "选择 GlassWire 数据库",
    "Choose GlassWire database"
);
label!(
    checking,
    "正在核对文件和流量分片",
    "Checking files and traffic partitions"
);
label!(
    withdrawn,
    "这批记录已撤销，请在下方的导入记录中选择恢复。",
    "This batch was withdrawn. Restore it from Imports below."
);
label!(
    writing,
    "正在写入历史库并核对字节数",
    "Writing history and checking byte totals"
);
label!(unavailable, "无法访问数据目录", "Data folder unavailable");
label!(verified, "已核对流量", "Traffic verified");
label!(
    paused,
    "导入已暂停，未发布不完整的记录。重新选择同一备份即可续传。",
    "Import paused. No partial data published. Select the same backup to resume."
);
label!(restored, "已恢复当前批次。", "Batch restored.");
label!(
    withdrawn_done,
    "已撤销当前批次，文件保留在本地，可随时恢复。",
    "Batch withdrawn. The file is still on this device and can be restored."
);
label!(preview, "导入预览", "Import preview");
label!(range, "时间范围", "Time range");
label!(shards, "统计分片", "Partitions");
label!(deduplicated, "去重后", "After deduplication");
label!(overlap, "重叠窗口", "Overlaps");
label!(files, "文件检查", "File check");
label!(no_manifest, "无校验清单", "No manifest");
label!(space, "空间估算", "Space estimate");
label!(
    single_part,
    "单个统计分片不含应用名称或域名映射。",
    "A single partition has no app names or DNS mappings."
);
label!(verify_open, "校验已有导入", "Verify existing import");
label!(confirm_import, "确认导入", "Confirm import");
label!(stopping, "正在停止…", "Stopping…");
label!(dismiss, "关闭提示", "Dismiss");
label!(confirm_withdraw, "确认撤销", "Confirm removal");
label!(keep, "保留", "Keep");
label!(import, "导入 GlassWire 历史", "Import GlassWire history");
label!(glasswire, "导入历史数据", "Import history");
label!(choose_folder, "选择备份目录", "Choose folder");
label!(choose_file, "选择数据库文件", "Choose file");
label!(
    drop_hint,
    "也可拖入单个统计分片或 RustWire .sqlite 副本",
    "Or drop one partition or a RustWire .sqlite copy here"
);
label!(
    source_hint,
    "选择或拖入含 glasswire.db 和 stats 的静态备份。导入后自动补充历史，重叠时段以本机记录为准。",
    "Choose or drop a static backup containing glasswire.db and stats. Local history takes priority over overlapping imports."
);
label!(local_library, "导入记录", "Imports");
label!(reload_batches, "刷新批次", "Refresh");
label!(empty_library, "暂无已导入的记录", "No imports yet");
label!(save_copy, "保存独立历史副本", "Save a separate copy");
label!(copy_directory, "复制数据目录", "Copy data folder");
label!(appearance, "外观", "Appearance");
label!(language, "语言", "Language");
label!(autostart, "开机自启", "Launch at login");
#[cfg(windows)]
label!(
    login_hint,
    "当前用户登录时启动 RustWire 并收起到托盘",
    "Start RustWire in the tray when you sign in"
);
#[cfg(windows)]
label!(
    login_conflict,
    "已有其他 RustWire 启动项，请先在原程序中关闭",
    "Another startup entry exists. Disable it in the original app first."
);
#[cfg(windows)]
label!(
    login_path,
    "程序路径不适合自动启动，请移至较短的固定路径",
    "Move RustWire to a shorter, permanent path first."
);
#[cfg(target_os = "macos")]
label!(
    login_hint,
    "当前用户登录时启动 RustWire，不自动开始记录",
    "Start RustWire at login without recording"
);
#[cfg(target_os = "macos")]
label!(
    login_unsupported,
    "需使用 macOS 13 或更高版本及 RustWire.app",
    "Requires macOS 13 or later and RustWire.app"
);
#[cfg(target_os = "macos")]
label!(
    login_approval,
    "请在系统设置 → 通用 → 登录项中允许 RustWire",
    "Allow RustWire in System Settings → General → Login Items"
);
label!(
    login_read_error,
    "无法读取登录启动项，请检查系统设置",
    "Cannot read login items. Check system settings."
);
label!(
    login_write_error,
    "未能更改开机自启，请检查系统权限后重试",
    "Cannot change startup. Check permissions and retry."
);
label!(login_working, "正在更新登录启动项…", "Updating login item…");
label!(system, "跟随系统", "System");
label!(light, "浅色", "Light");
label!(dark, "深色", "Dark");
label!(motion, "界面动效", "Motion");
label!(motion_off, "关闭", "Off");
label!(
    motion_hint,
    "页面切换、面板展开与提示浮层",
    "Page transitions, panels and tooltips"
);
label!(navigation, "导航位置", "Navigation");
label!(
    narrow,
    "窄窗口自动使用顶部导航",
    "Narrow windows use the top bar"
);
label!(top, "顶部", "Top");
label!(side, "侧边", "Side");
label!(welcome, "开始使用 RustWire", "Welcome to RustWire");
label!(back_to_history, "返回历史", "Back to history");

pub fn picker_failed(error: impl Display) -> String {
    if super::english() {
        format!("Cannot open file picker: {error}")
    } else {
        format!("无法打开文件选择器：{error}")
    }
}

// Keep the original error chain for unknown filesystem/provider errors.
// The storage and import crates keep their existing wire and CLI messages.
fn import_error(error: &anyhow::Error) -> String {
    error
        .chain()
        .map(|e| {
            let detail = e.to_string();
            match detail.as_str() {
                "只支持本地磁盘上的静态备份" => "Use a static backup on a local disk",
                "找不到备份，请选择包含 glasswire.db 和 stats 的文件夹" => {
                    "Backup not found. Choose a folder containing glasswire.db and stats."
                }
                "请选择 glasswire.db 或保留原文件名的 GlassWire 统计分片" => {
                    "Select glasswire.db or a partition with its original filename."
                }
                "所选文件夹缺少主库 glasswire.db" => {
                    "The selected folder is missing glasswire.db."
                }
                "只有主库无法还原流量，请同时提供同一份备份下的 stats 文件夹" => {
                    "Include the stats folder from the same backup to restore traffic."
                }
                "备份在操作期间发生变化，结果已放弃" => {
                    "Backup changed during import. Results discarded."
                }
                "目标属于另一个批次，拒绝覆盖" => {
                    "The destination belongs to another batch and was not overwritten."
                }
                "缺少常规数据库文件" => "Expected a database file",
                "主库 glasswire.db 不可用" => "Cannot open glasswire.db",
                "需要 glasswire.db 和 stats/ 完整备份目录" => {
                    "Select the complete backup containing glasswire.db and stats/"
                }
                "检测到配套 WAL/SHM；只接受静态备份，不要删除日志" => {
                    "WAL/SHM detected. Use a closed backup and do not delete the logs"
                }
                "备份仍在写入或不可读" => "Backup is active or unreadable",
                "文件正被独占写入" => "File is locked for writing",
                "不接受重定向的输入" => "Redirected input is not supported",
                "备份在复制期间发生变化" => "Backup changed during the copy",
                "SHA256 清单不一致，备份存在缺失、增补或损坏" => {
                    "SHA256 manifest mismatch. Files are missing, added or damaged"
                }
                "历史库完整性检查失败" => "History integrity check failed",
                "历史库对账失败" => "History totals do not match",
                "目标已存在，拒绝覆盖" => {
                    "Destination exists and will not be overwritten"
                }
                "已有导入任务或输出目录不可写" => {
                    "Import already running or destination not writable"
                }
                "已有导入任务正在使用该输出文件" => {
                    "Another import is using this destination"
                }
                "必须保留原始 GlassWire 分片文件名" => {
                    "Keep the original GlassWire partition filename"
                }
                "发现未登记或不支持的分片" => "Unregistered or unsupported partition",
                "主库没有可用统计分片" => "No usable traffic partitions in this backup",
                "已取消" => "Cancelled",
                _ => return detail,
            }
            .to_string()
        })
        .collect::<Vec<_>>()
        .join(": ")
}

pub fn preflight_failed(error: anyhow::Error) -> String {
    if super::english() {
        format!("Preflight failed: {}", import_error(&error))
    } else {
        format!("预检未通过：{error:#}")
    }
}

pub fn publish_failed(error: anyhow::Error) -> String {
    if super::english() {
        format!("History not published: {}", import_error(&error))
    } else {
        format!("没有发布历史库：{error:#}")
    }
}

pub fn shard_count(
    second: impl Display,
    half_minute: impl Display,
    ten_minutes: impl Display,
) -> String {
    if super::english() {
        format!("1s: {second}, 30s: {half_minute}, 10min: {ten_minutes}")
    } else {
        format!("秒级 {second} 个，30 秒级 {half_minute} 个，10 分钟级 {ten_minutes} 个")
    }
}

pub fn dedup_totals(rows: impl Display, rx: impl Display, tx: impl Display) -> String {
    if super::english() {
        format!("{rows} rows, ↓ {rx}, ↑ {tx}")
    } else {
        format!("{rows} 条，下载 {rx}，上传 {tx}")
    }
}

pub fn overlap_totals(identical: impl Display, fine: impl Display, coarse: impl Display) -> String {
    if super::english() {
        format!("{identical} identical, {fine} finer, {coarse} coarser")
    } else {
        format!("{identical} 个一致，{fine} 个选细，{coarse} 个选粗")
    }
}

pub fn file_totals(summary: impl Display, ignored: impl Display) -> String {
    if super::english() {
        format!("{summary}, {ignored} orphan files skipped")
    } else {
        format!("{summary}，跳过 {ignored} 个孤立伴随文件")
    }
}

pub fn manifest(count: impl Display) -> String {
    if super::english() {
        format!("{count} entries matched")
    } else {
        format!("清单 {count} 项一致")
    }
}

pub fn estimate(size: impl Display) -> String {
    if super::english() {
        format!("About {size} plus room for indexes and temporary files")
    } else {
        format!("约 {size}，请为索引和临时文件另留空间")
    }
}

pub fn withdraw_prompt(start: impl Display, end: impl Display) -> String {
    if super::english() {
        format!("Remove the import from {start} to {end} from totals? The file can be restored.")
    } else {
        format!("撤销 {start} 至 {end} 的导入？该批次会从统计中移除，文件仍可恢复。")
    }
}

pub fn batch(key: impl Display) -> String {
    if super::english() {
        format!("Batch {key}")
    } else {
        format!("批次 {key}")
    }
}

pub fn invalid_files(count: impl Display) -> String {
    if super::english() {
        format!("{count} incompatible or damaged files skipped.")
    } else {
        format!("{count} 个文件格式不兼容或已损坏，未载入。")
    }
}
