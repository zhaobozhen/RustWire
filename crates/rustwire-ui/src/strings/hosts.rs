pub const REGION: &str = "地区";
pub const PUBLIC_DNS: &str = "公共 DNS";
pub const TIME_SYNC: &str = "时间同步";
pub const ENDPOINT_HINT: &str = "按服务商公布的 IP 离线标注，不代表实际通信协议。";
pub const NO_DOMAIN: &str = "无域名";
pub const SERVICE: &str = "服务";
pub const SERVICE_HINT: &str = "按候选域名离线匹配，仅供参考，不代表身份验证或实际访问。";
pub const LAN: &str = "局域网";
pub const LOOPBACK: &str = "本机回环";
pub const SHARED: &str = "共享地址";
pub const RESERVED: &str = "特殊地址";
pub const PROVIDER: &str = "DB-IP";

pub fn source() -> String {
    format!(
        "{} · IP to Country Lite {} · CC BY 4.0。归属地为离线估算，不代表实际物理位置。",
        utopia_geo::ATTRIBUTION,
        utopia_geo::edition()
    )
}
