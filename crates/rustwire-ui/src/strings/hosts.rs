label!(region, "地区", "Region");
label!(public_dns, "公共 DNS", "Public DNS");
label!(time_sync, "时间同步", "Time sync");
label!(
    endpoint_hint,
    "按服务商公布的 IP 离线标注，不代表实际通信协议。",
    "Offline IP label based on provider listings, not a protocol check."
);
label!(no_domain, "无域名", "No domain");
label!(service, "服务", "Service");
label!(
    service_hint,
    "按候选域名离线匹配，仅供参考，不代表身份验证或实际访问。",
    "Offline match against possible domains. Not proof of identity or a visit."
);
label!(lan, "局域网", "LAN");
label!(loopback, "本机回环", "Loopback");
label!(shared, "共享地址", "Shared");
label!(reserved, "特殊地址", "Reserved");
pub const PROVIDER: &str = "DB-IP";

pub fn source() -> String {
    if super::english() {
        format!(
            "{} · IP to Country Lite {} · CC BY 4.0. Offline estimate, not a physical location.",
            utopia_geo::ATTRIBUTION,
            utopia_geo::edition()
        )
    } else {
        format!(
            "{} · IP to Country Lite {} · CC BY 4.0。归属地为离线估算，不代表实际物理位置。",
            utopia_geo::ATTRIBUTION,
            utopia_geo::edition()
        )
    }
}
