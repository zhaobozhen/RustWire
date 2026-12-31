label!(
    exe_missing,
    "无法定位程序所在目录",
    "Cannot locate the application folder"
);
#[cfg(not(target_os = "macos"))]
label!(
    data_dir_missing,
    "找不到本地应用数据目录",
    "Local application data not found"
);
label!(
    settings_link,
    "设置文件不可为链接",
    "The settings file cannot be a link"
);
label!(
    service_batch,
    "不能撤销服务数据",
    "Service data cannot be withdrawn"
);
label!(invalid, "批次已不可用", "Batch unavailable");
label!(
    duplicate,
    "已有同名批次",
    "A batch with this name already exists"
);
label!(
    changed,
    "批次已发生变化，请先重新载入",
    "Batch changed. Reload first."
);
label!(
    in_use,
    "无法切换批次，请先关闭其他占用该历史库的程序",
    "Cannot switch batches. Close other programs using the library."
);
