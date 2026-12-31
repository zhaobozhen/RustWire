use std::fmt::Display;

pub const REMOTE_HOST: &str = "IP 地址";
pub const ADDRESS_AND_DOMAIN: &str = "IP 地址 / 域名";
pub const APP_NAME: &str = "应用名称";
pub const SHARE: &str = "占比";
pub const SELECTED_RANGE: &str = "所选区间";
pub const APP_DRILL: &str = "查看该应用关联的远端地址";
pub const HOST_DRILL: &str = "查看与该地址通信的应用";
pub const APP_PATH: &str = "应用路径";
pub const DNS_CANDIDATES: &str = "候选域名与解析时间";
pub const BACKUP_DNS: &str = "备份中的域名映射";
pub const RECORDED: &str = "有记录";
pub const READING_DETAIL: &str = "正在读取明细…";
pub const FIRST: &str = "首条记录";
pub const LAST: &str = "末段截止";
pub const HOSTS: &str = "关联远端地址";
pub const APPS: &str = "关联应用";
pub const PORTS: &str = "远程端口 / 协议编号";
pub const USAGE: &str = "区间用量";
pub const HOST_RANKING: &str = "远端排行";
pub const APP_RANKING: &str = "应用排行";
pub const DRILL_HINT: &str = "单击详情 · 双击反查";
pub const EXPORT: &str = "将当前筛选的所有页导出为 CSV";
pub const QUERYING: &str = "查询中…";
pub const NO_RESULTS: &str = "没有匹配项，按 Esc 清除搜索";
pub const MISSING_SAMPLES: &str = "该区间没有可比较的快照";
pub const NO_TRAFFIC: &str = "该区间没有流量记录";

pub fn copy_range(
    start: impl Display,
    end: impl Display,
    rx: impl Display,
    tx: impl Display,
) -> String {
    format!("{start} / {end}\n下载 {rx} B\n上传 {tx} B")
}

pub fn item_count(count: impl Display) -> String {
    format!("{count} 个")
}

pub fn rows(count: impl Display) -> String {
    format!("{count} 项")
}
