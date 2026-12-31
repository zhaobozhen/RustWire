//! Presets are local configuration, not new history formats. Host names are
//! derived from validated components; never append a user-supplied URL.
use crate::{Backend, Target};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Preset {
    #[default]
    Folder,
    WebDav,
    S3,
    CloudflareR2,
    AmazonS3,
    GoogleDrive,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Jurisdiction {
    #[default]
    Default,
    Eu,
    Us,
    FedRamp,
}
impl Jurisdiction {
    // https://developers.cloudflare.com/r2/api/tokens/
    fn suffix(self) -> &'static str {
        match self {
            Self::Default => "",
            Self::Eu => ".eu",
            Self::Us => ".us",
            Self::FedRamp => ".fedramp",
        }
    }
}
impl Preset {
    pub fn generic(backend: Backend) -> Self {
        match backend {
            Backend::Folder => Self::Folder,
            Backend::WebDav => Self::WebDav,
            Backend::S3 => Self::S3,
            Backend::GoogleDrive => Self::GoogleDrive,
        }
    }
    pub fn backend(self) -> Backend {
        match self {
            Self::Folder => Backend::Folder,
            Self::WebDav => Backend::WebDav,
            Self::AmazonS3 | Self::CloudflareR2 | Self::S3 => Backend::S3,
            Self::GoogleDrive => Backend::GoogleDrive,
        }
    }

    pub fn configure(
        self,
        mut target: Target,
        jurisdiction: Jurisdiction,
    ) -> Result<Target, &'static str> {
        if target.backend != self.backend() {
            return Err("存储类型不匹配，请重新选择");
        }
        match self {
            Self::CloudflareR2 => {
                let id = target.location.trim();
                if id.len() != 32 || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
                    return Err("请填写 Cloudflare 的 32 位十六进制账户 ID，不是访问密钥或网址");
                }
                target.location = format!(
                    "https://{}{}.r2.cloudflarestorage.com",
                    id.to_ascii_lowercase(),
                    jurisdiction.suffix()
                );
                target.region = "auto".into();
                target.virtual_host = false;
            }
            Self::AmazonS3 => {
                let region = target.region.trim().to_ascii_lowercase();
                let parts = region.split('-').collect::<Vec<_>>();
                if !(3..=4).contains(&parts.len())
                    || parts[0].len() != 2
                    || !parts[..parts.len() - 1]
                        .iter()
                        .all(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_lowercase()))
                    || parts
                        .last()
                        .and_then(|s| s.parse::<u8>().ok())
                        .is_none_or(|n| n == 0)
                    || !region
                        .bytes()
                        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
                    || region.starts_with("us-iso")
                {
                    return Err(
                        "请填写存储桶实际区域，如 us-east-1 或 cn-north-1；特殊分区请用自定义 S3",
                    );
                }
                let suffix = if region.starts_with("cn-") {
                    "amazonaws.com.cn"
                } else {
                    "amazonaws.com"
                };
                target.location = format!("https://s3.{region}.{suffix}");
                target.region = region;
                // OpenDAL disallows a dotted bucket in a virtual host.
                target.virtual_host = !target.bucket.contains('.');
            }
            Self::GoogleDrive if target.google.is_none() => return Err("请先使用 Google 账号登录"),
            _ => {}
        }
        target.preset = Some(self);
        Ok(target)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn r2_pins_the_account_host_signing_region_and_style() {
        let account = "abcdef0123456789abcdef0123456789";
        for (j, sub) in [
            (Jurisdiction::Default, ""),
            (Jurisdiction::Eu, ".eu"),
            (Jurisdiction::Us, ".us"),
            (Jurisdiction::FedRamp, ".fedramp"),
        ] {
            let mut t = Target::new(Backend::S3, account.to_ascii_uppercase());
            t.virtual_host = true;
            t.bucket = "my-vault".into();
            let t = Preset::CloudflareR2.configure(t, j).unwrap();
            assert_eq!(
                t.location,
                format!("https://{account}{sub}.r2.cloudflarestorage.com")
            );
            assert_eq!(t.region, "auto");
            assert!(!t.virtual_host);
            assert_eq!(t.bucket, "my-vault");
        }
        for id in [
            "",
            "https://not-r2.test",
            "0123456789abcdef0123456789abcd@e",
        ] {
            assert!(
                Preset::CloudflareR2
                    .configure(Target::new(Backend::S3, id.into()), Jurisdiction::Default)
                    .is_err()
            );
        }
    }
    #[test]
    fn aws_presets_use_the_bucket_region() {
        for (region, suffix) in [
            ("us-east-1", "com"),
            ("ap-east-1", "com"),
            ("cn-northwest-1", "com.cn"),
            ("us-gov-east-1", "com"),
        ] {
            let mut t = Target::new(Backend::S3, "https://unused.invalid".into());
            t.region = region.into();
            t.bucket = "vault".into();
            let t = Preset::AmazonS3
                .configure(t, Jurisdiction::Default)
                .unwrap();
            assert_eq!(
                t.location,
                format!("https://s3.{region}.amazonaws.{suffix}")
            );
            assert!(t.virtual_host);
        }
        for region in [
            "",
            "us-west-2/",
            "us-west-2.evil.test",
            "eu-@-1",
            "cn-north-0",
        ] {
            let mut t = Target::new(Backend::S3, String::new());
            t.region = region.into();
            assert!(
                Preset::AmazonS3
                    .configure(t, Jurisdiction::Default)
                    .is_err()
            );
        }
    }
}
