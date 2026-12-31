use std::{
    io::{self, Read},
    os::{fd::AsRawFd, unix::process::CommandExt},
    path::Path,
    process::{Command, Stdio},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

const MAX_BYTES: usize = 16 * 1024 * 1024;
const BASIC: &str = "state,bytes_in,bytes_out";

pub(super) fn capture(stop: &AtomicBool) -> io::Result<String> {
    let capture = |columns| {
        run(
            Path::new("/usr/bin/nettop"),
            Duration::from_secs(4),
            MAX_BYTES,
            stop,
            columns,
        )
    };
    match capture("state,bytes_in,bytes_out,rtt_avg") {
        // An older nettop may reject a column. Keep the original snapshot
        // usable; the observer still enforces its elapsed-time limit.
        Err(e) if e.kind() == io::ErrorKind::Unsupported => capture(BASIC),
        result => result,
    }
}

fn run(
    program: &Path,
    timeout: Duration,
    cap: usize,
    stop: &AtomicBool,
    columns: &str,
) -> io::Result<String> {
    if stop.load(Ordering::Acquire) {
        return Err(io::ErrorKind::Interrupted.into());
    }
    let started = Instant::now();
    let mut child = Command::new(program)
        .args(["-n", "-L", "1", "-s", "1", "-x", "-J", columns])
        .env("LC_ALL", "C")
        .process_group(0)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()?;
    let result = (|| {
        let mut pipe = child
            .stdout
            .take()
            .ok_or_else(|| io::Error::other("缺少 nettop 输出管道"))?;
        let mut buffer = [0u8; 16384];
        let mut bytes = Vec::new();
        let mut input = libc::pollfd {
            fd: pipe.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        let mut eof = false;
        loop {
            if stop.load(Ordering::Acquire) {
                return Err(io::ErrorKind::Interrupted.into());
            }
            if started.elapsed() >= timeout {
                return Err(io::ErrorKind::TimedOut.into());
            }
            if eof {
                if let Some(status) = child.try_wait()? {
                    return Ok((status, bytes));
                }
                std::thread::sleep(Duration::from_millis(5));
                continue;
            }
            match unsafe { libc::poll(&mut input, 1, 25) } {
                -1 => {
                    let error = io::Error::last_os_error();
                    if error.kind() != io::ErrorKind::Interrupted {
                        return Err(error);
                    }
                }
                0 => (),
                _ if input.revents & (libc::POLLERR | libc::POLLNVAL) != 0 => {
                    return Err(io::ErrorKind::BrokenPipe.into());
                }
                _ => match pipe.read(&mut buffer) {
                    Ok(0) => eof = true,
                    Ok(size) if size > cap - bytes.len() => {
                        return Err(io::ErrorKind::FileTooLarge.into());
                    }
                    Ok(size) => bytes.extend_from_slice(&buffer[..size]),
                    Err(error) if error.kind() == io::ErrorKind::Interrupted => (),
                    Err(error) => return Err(error),
                },
            }
        }
    })();
    let (status, bytes) = result.inspect_err(|_| {
        unsafe { libc::killpg(child.id() as i32, libc::SIGKILL) };
        let _ = child.kill();
        let _ = child.wait();
    })?;
    if !status.success() {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "nettop 采样中断",
        ));
    }
    String::from_utf8(bytes).map_err(|_| io::ErrorKind::InvalidData.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, os::unix::fs::PermissionsExt};

    #[test]
    fn helper_timeout_applies_before_and_after_pipe_eof() {
        let dir = tempfile::tempdir().unwrap();
        let script = dir.path().join("test-helper");
        let execute = |body: &str| {
            fs::write(&script, format!("#!/bin/sh\n{body}\n")).unwrap();
            fs::set_permissions(&script, fs::Permissions::from_mode(0o700)).unwrap();
            run(
                &script,
                Duration::from_millis(350),
                1024,
                &AtomicBool::new(false),
                BASIC,
            )
        };
        assert_eq!(execute("printf hello").unwrap(), "hello");
        assert!(execute("printf partial; exit 5").is_err());
        assert_eq!(
            execute("printf '\\377'").unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
        assert_eq!(
            execute("printf '%02000d' 0").unwrap_err().kind(),
            io::ErrorKind::FileTooLarge
        );
        for slow in ["sleep 5 & wait", "exec 1>&-; sleep 5"] {
            let start = Instant::now();
            assert_eq!(execute(slow).unwrap_err().kind(), io::ErrorKind::TimedOut);
            assert!(start.elapsed() < Duration::from_secs(2));
        }
        assert_eq!(
            run(
                &script,
                Duration::from_secs(5),
                2048,
                &AtomicBool::new(true),
                BASIC,
            )
            .unwrap_err()
            .kind(),
            io::ErrorKind::Interrupted
        );
    }
}
