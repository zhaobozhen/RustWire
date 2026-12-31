pub const COUNTRY: &str = "国家 / 地区";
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
