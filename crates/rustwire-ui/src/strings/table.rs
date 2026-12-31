use std::fmt::Display;

label!(
    address_and_domain,
    "服务 / IP 地址 / 域名",
    "Service / IP / Domain"
);
label!(app_name, "应用名称", "App");
label!(share, "占比", "Share");
label!(selected_range, "所选区间", "Selection");
label!(
    app_drill,
    "查看该应用关联的远端地址",
    "Show hosts for this app"
);
label!(
    host_drill,
    "查看与该地址通信的应用",
    "Show apps using this host"
);
label!(app_path, "应用路径", "App path");
label!(
    dns_candidates,
    "候选域名与解析时间",
    "Possible domains and lookup times"
);
label!(backup_dns, "备份中的域名映射", "Imported DNS records");
label!(recorded, "有记录", "Recorded");
label!(reading_detail, "正在读取明细…", "Loading details…");
label!(first, "首条记录", "First seen");
label!(last, "末段截止", "Last interval end");
label!(hosts, "关联远端地址", "Hosts");
label!(apps, "关联应用", "Apps");
label!(ports, "远程端口 / 协议编号", "Remote port / Protocol");
label!(usage, "区间用量", "Usage");
label!(host_ranking, "远端排行", "Top hosts");
label!(app_ranking, "应用排行", "Top apps");
label!(
    drill_hint,
    "单击详情 · 双击反查",
    "Click for details · Double-click to trace"
);
label!(
    export,
    "将当前筛选的所有页导出为 CSV",
    "Export all matching pages to CSV"
);
label!(querying, "查询中…", "Loading…");
label!(
    no_results,
    "没有匹配项，按 Esc 清除搜索",
    "No matches. Press Esc to clear."
);
label!(
    missing_samples,
    "该区间没有可比较的快照",
    "No comparable snapshots in this range"
);
label!(no_traffic, "该区间没有流量记录", "No traffic in this range");

pub fn copy_range(
    start: impl Display,
    end: impl Display,
    rx: impl Display,
    tx: impl Display,
) -> String {
    if super::english() {
        format!("{start} / {end}\nDownloaded {rx} B\nUploaded {tx} B")
    } else {
        format!("{start} / {end}\n下载 {rx} B\n上传 {tx} B")
    }
}

pub fn item_count(count: impl Display) -> String {
    if super::english() {
        format!("{count}")
    } else {
        format!("{count} 个")
    }
}

pub fn rows(count: impl Display) -> String {
    if super::english() {
        format!("{count}")
    } else {
        format!("{count} 项")
    }
}
