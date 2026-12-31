//! Offline hints for one displayed DNS candidate, never for an IP or process.
use gpui::{Image, ImageFormat};
use std::sync::{Arc, OnceLock};

include!(concat!(env!("OUT_DIR"), "/services.rs"));

pub struct Service {
    pub name: &'static str,
    pub info: &'static str,
    tint: Option<&'static str>,
    svg: pictogram_core::Svg,
    images: [OnceLock<Arc<Image>>; 2],
}

fn english_name(name: &str) -> &str {
    match name {
        "哔哩哔哩" => "Bilibili",
        "腾讯" => "Tencent",
        "微信" => "WeChat",
        "百度" => "Baidu",
        "知乎" => "Zhihu",
        "淘宝" => "Taobao",
        "小米" => "Xiaomi",
        "华为" => "Huawei",
        "米哈游" => "miHoYo",
        "豆包" => "Doubao",
        "通义千问" => "Qwen",
        "腾讯云" => "Tencent Cloud",
        "阿里云" => "Alibaba Cloud",
        "微博" => "Weibo",
        "网易云音乐" => "NetEase Cloud Music",
        "快手" => "Kuaishou",
        "小红书" => "RedNote",
        "腾讯云 DNSPod" => "Tencent Cloud DNSPod",
        _ => name,
    }
}
pub fn brand(name: &'static str) -> &'static str {
    crate::strings::choose(name, english_name(name))
}
impl Service {
    pub fn display_name(&self) -> &'static str {
        brand(self.name)
    }
    pub fn description(&self) -> String {
        if crate::strings::english() {
            self.info
                .replace("影音", "Media")
                .replace("网站分析", "Analytics")
                .replace("电子邮件", "Email")
        } else {
            self.info.into()
        }
    }
    const fn new(
        name: &'static str,
        info: &'static str,
        tint: Option<&'static str>,
        svg: pictogram_core::Svg,
    ) -> Self {
        Self {
            name,
            info,
            tint,
            svg,
            images: [const { OnceLock::new() }; 2],
        }
    }

    pub fn icon(&self, dark: bool) -> Arc<Image> {
        // Share fixed colors across themes. Some multicolor logos (e.g.
        // Kimi) mix fixed paths with a foreground inherited from the UI.
        let foreground = self.svg.body.contains("currentColor");
        self.images[usize::from(dark && (self.tint.is_some() || foreground))]
            .get_or_init(|| {
                let mut svg = self.svg.to_string();
                if let Some(tint) = self.tint.or(foreground.then_some("000000")) {
                    let color = match (dark, tint) {
                        (
                            true,
                            "000000" | "181717" | "191919" | "161616" | "313131" | "362D59"
                            | "242424" | "0E1128" | "141526" | "414141",
                        ) => "F0F0F0",
                        (true, "002991" | "0070D1" | "0052CC") => "739EFF",
                        (false, "FFB441" | "FBB040") => "272727",
                        _ => tint,
                    };
                    // Lobe mono uses currentColor; Simple Icons inherits fill.
                    let field = if foreground || self.svg.attrs.contains("currentColor") {
                        "color"
                    } else {
                        "fill"
                    };
                    svg = svg.replacen("<svg ", &format!("<svg {field}=\"#{color}\" "), 1);
                }
                Arc::new(Image::from_bytes(ImageFormat::Svg, svg.into_bytes()))
            })
            .clone()
    }

    fn matches(&self, term: &str) -> bool {
        self.name.to_ascii_lowercase().contains(term)
            || english_name(self.name).to_ascii_lowercase().contains(term)
    }
}

pub fn is_service_search(term: &str) -> bool {
    !term.is_empty() && SERVICES.iter().any(|s| s.matches(term))
}

pub fn matches(name: &str, term: &str) -> bool {
    lookup(name).is_some_and(|service| service.matches(term))
}

pub fn lookup(name: &str) -> Option<&'static Service> {
    let name = name.strip_suffix('.').unwrap_or(name);
    if name.len() > 253
        || !name.split('.').all(|label| {
            (1..=63).contains(&label.len())
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
    {
        return None;
    }
    let lower = name.to_ascii_lowercase();
    let mut host = lower.as_str();
    if let Some(service) = by_rule(host, true) {
        return Some(service);
    }
    loop {
        if let Some(service) = by_rule(host, false) {
            return Some(service);
        }
        host = host.split_once('.')?.1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn english_brand_search_keeps_domain_boundaries() {
        assert!(matches("i0.hdslb.com", "bilibili"));
        assert!(!matches("hdslb.com.example.org", "bilibili"));
        assert!(matches("i0.hdslb.com", "哔哩"));
    }
    #[test]
    fn boundaries_exact_overrides_and_shared_infrastructure() {
        for (host, expected) in [
            ("Download-CDN.JetBrains.COM.", "JetBrains"),
            ("chatgpt.com", "ChatGPT"),
            ("dl.google.com", "Google"),
            ("api.openai.com", "OpenAI"),
            ("chat.openai.com", "ChatGPT"),
            ("other.chat.openai.com", "OpenAI"),
            ("i0.hdslb.com", "哔哩哔哩"),
            ("rr1.googlevideo.com", "YouTube"),
            ("raw.githubusercontent.com", "GitHub"),
            ("img.qpic.cn", "腾讯"),
            ("wx.weixin.qq.com", "微信"),
            ("qq.com", "QQ"),
            ("gemini.google.com", "Gemini"),
            ("drive.google.com", "Google Drive"),
            ("copilot-proxy.githubusercontent.com", "GitHub Copilot"),
            ("app.xhscdn.com", "小红书"),
            ("music.163.com", "网易云音乐"),
            ("files.pythonhosted.org", "PyPI"),
            ("login.tailscale.com", "Tailscale"),
            ("api.rustdesk.com", "RustDesk"),
        ] {
            assert_eq!(lookup(host).map(|s| s.name), Some(expected), "{host}");
        }
        for host in [
            "",
            "1.1.1.1",
            "evilgoogle.com",
            "google.com.evil.test",
            "https://www.google.com",
            "a..google.com",
            "-a.google.com",
            "google.com..",
            "github.com@bad.test",
            "a.cloudfront.net",
            "tenant.github.io",
            "x.azureedge.net",
            "tenant.vercel.app",
            "example.ts.net",
            "notrustdesk.com",
        ] {
            assert!(lookup(host).is_none(), "{host}");
        }
        assert_eq!(lookup("chatgpt.com").unwrap().info, "OpenAI");
        assert_eq!(lookup("googlevideo.com").unwrap().info, "Google · 影音");
    }

    #[test]
    fn all_service_icons_render_in_both_themes() {
        let renderer = gpui::SvgRenderer::new(Arc::new(()));
        for service in &SERVICES {
            for dark in [false, true] {
                let icon = service.icon(dark);
                assert!(Arc::ptr_eq(&icon, &service.icon(dark)));
                let rendered = renderer.render_single_frame(&icon.bytes, 1.).unwrap();
                let pixels = rendered.as_bytes(0).unwrap();
                if service.name == "Kimi" && dark {
                    assert!(
                        pixels
                            .as_chunks::<4>()
                            .0
                            .iter()
                            .any(|p| p.iter().all(|v| *v > 220))
                    );
                }
                if matches!(service.name, "Google" | "Microsoft" | "Figma") {
                    let colors = pixels
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .filter(|p| p[3] == 255)
                        .collect::<std::collections::HashSet<_>>();
                    assert!(colors.len() >= 4, "{}", service.name);
                    assert!(Arc::ptr_eq(&icon, &service.icon(!dark)));
                }
                assert_eq!(pixels.len(), 48 * 48 * 4, "{}", service.name);
                assert!(
                    pixels.as_chunks::<4>().0.iter().any(|p| p[3] > 128),
                    "{}",
                    service.name
                );
            }
        }
    }
}
