#[cfg(windows)]
#[path = "package_win.rs"]
mod imp;

#[cfg(windows)]
fn main() -> anyhow::Result<()> {
    imp::run()
}

#[cfg(target_os = "macos")]
mod macos_package;

#[cfg(target_os = "macos")]
fn main() -> anyhow::Result<()> {
    macos_package::run()
}

#[cfg(not(any(windows, target_os = "macos")))]
fn main() {}

#[cfg(any(windows, target_os = "macos"))]
fn sha256_file(path: &std::path::Path) -> std::io::Result<String> {
    use sha2::{Digest, Sha256};
    use std::io::{ErrorKind, Read};
    let mut file = std::fs::File::open(path)?;
    let mut hash = Sha256::new();
    let mut buf = [0; 16 * 1024];
    loop {
        match file.read(&mut buf) {
            Ok(0) => return Ok(hex::encode(hash.finalize())),
            Ok(n) => hash.update(&buf[..n]),
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        }
    }
}

#[cfg(all(test, any(windows, target_os = "macos")))]
#[test]
fn file_digest_matches_lowercase_hex_across_read_boundaries() {
    let file = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(file.path(), vec![0u8; 32 * 1024 + 1]).unwrap();
    assert_eq!(
        sha256_file(file.path()).unwrap(),
        "7ef43086d6ff0877a42e27bfa629270eacb2e6a327950020a4e426f0281a1e63"
    );
}
