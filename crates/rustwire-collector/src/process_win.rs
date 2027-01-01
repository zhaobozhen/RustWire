use rustwire_core::Process;
use std::collections::HashMap;
use windows_sys::Win32::{
    Foundation::{CloseHandle, FILETIME},
    System::Threading::*,
};

pub const UNIX_BASE: u64 = 116_444_736_000_000_000;
pub fn seconds(t: u64) -> i64 {
    (t.saturating_sub(UNIX_BASE) / 10_000_000) as i64
}

pub fn lookup(pid: u32) -> Option<Process> {
    // SAFETY: Query-only handle, closed regardless of which queries succeed.
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle.is_null() {
            return None;
        }
        let mut times = [FILETIME::default(); 4];
        let ok = GetProcessTimes(
            handle,
            &mut times[0],
            &mut times[1],
            &mut times[2],
            &mut times[3],
        );
        let mut buf = vec![0u16; 512];
        let mut n = buf.len() as u32;
        let mut image = QueryFullProcessImageNameW(handle, 0, buf.as_mut_ptr(), &mut n);
        if image == 0 && windows_sys::Win32::Foundation::GetLastError() == 122 {
            buf.resize(32768, 0);
            n = buf.len() as u32;
            image = QueryFullProcessImageNameW(handle, 0, buf.as_mut_ptr(), &mut n);
        }
        CloseHandle(handle);
        if ok == 0 {
            return None;
        }
        let created =
            (u64::from(times[0].dwHighDateTime) << 32) | u64::from(times[0].dwLowDateTime);
        Some(Process {
            pid,
            created,
            path: if image == 0 {
                String::new()
            } else {
                String::from_utf16_lossy(&buf[..n as usize])
            },
        })
    }
}

// Resolve only unambiguous local volume roots, once per process-event batch.
// Never probe a path, follow a link, or reinterpret an existing history row.
fn drive_roots() -> Vec<(String, char)> {
    use windows_sys::Win32::Storage::FileSystem::{GetLogicalDrives, QueryDosDeviceW};
    // SAFETY: no input pointers. A failed enumeration leaves paths untouched.
    let drives = unsafe { GetLogicalDrives() };
    let mut roots = Vec::new();
    for i in 0..26 {
        if drives & (1 << i) == 0 {
            continue;
        }
        let letter = b'A' + i;
        let name = [u16::from(letter), 58, 0];
        let mut buf = [0u16; 512];
        // SAFETY: name is terminated. Only the first (current) mapping is relevant.
        let n = unsafe { QueryDosDeviceW(name.as_ptr(), buf.as_mut_ptr(), buf.len() as u32) };
        if n == 0 {
            continue;
        }
        let units = buf[..n as usize]
            .split(|c| *c == 0)
            .next()
            .unwrap_or_default();
        if let Ok(root) = String::from_utf16(units)
            && root
                .strip_prefix(r"\Device\HarddiskVolume")
                .is_some_and(|v| v.parse::<u32>().is_ok())
        {
            roots.push((root, char::from(letter)));
        }
    }
    roots
}

fn drive_path(path: &str, roots: &[(String, char)]) -> Option<String> {
    let mut matches = roots.iter().filter_map(|(root, drive)| {
        if !path.get(..root.len())?.eq_ignore_ascii_case(root) {
            return None;
        }
        let suffix = &path[root.len()..];
        (suffix.starts_with('\\') && !suffix.starts_with(r"\\") && !suffix.contains(':'))
            .then_some((drive, suffix))
    });
    let (drive, suffix) = matches.next()?;
    matches
        .next()
        .is_none()
        .then(|| format!("{drive}:{suffix}"))
}

#[derive(Debug)]
pub(super) struct Lifetime {
    pub process: Process,
    pub exited: Option<u64>,
}
#[derive(Default)]
pub(super) struct Cache {
    observed: HashMap<u32, Vec<Lifetime>>,
    current: HashMap<u32, Option<Process>>,
}
impl Cache {
    pub fn update(&mut self, list: Vec<Lifetime>) {
        self.current.clear();
        let mut roots = None;
        for mut next in list {
            if next.process.path.starts_with(r"\Device\HarddiskVolume")
                && let Some(path) =
                    drive_path(&next.process.path, roots.get_or_insert_with(drive_roots))
            {
                next.process.path = path;
            }
            let set = self.observed.entry(next.process.pid).or_default();
            if let Some(item) = set
                .iter_mut()
                .find(|v| v.process.created == next.process.created)
            {
                if next.exited.is_some() {
                    item.exited = next.exited
                }
                if item.process.path.is_empty() {
                    item.process.path = next.process.path;
                }
            } else {
                for prev in &mut *set {
                    if prev.exited.is_none() && prev.process.created < next.process.created {
                        prev.exited = Some(next.process.created - 1)
                    }
                }
                set.push(next);
            }
        }
    }
    pub fn resolve(&mut self, pid: u32, at: u64) -> Process {
        // Never associate a delayed event with a process that reused this PID.
        let candidate = self
            .observed
            .get(&pid)
            .into_iter()
            .flatten()
            .filter(|life| life.process.created <= at && life.exited.is_none_or(|end| at <= end))
            .max_by_key(|life| life.process.created);
        if let Some(live) = self.current.entry(pid).or_insert_with(|| lookup(pid))
            && live.created <= at
            && !live.path.is_empty()
            && candidate.is_none_or(|life| life.process.created <= live.created)
        {
            return live.clone();
        }
        candidate.map(|v| v.process.clone()).unwrap_or(Process {
            pid,
            ..Default::default()
        })
    }
    pub fn expire(&mut self, time: i64) {
        self.observed.retain(|_, set| {
            set.retain(|v| seconds(v.exited.unwrap_or(v.process.created)) >= time - 90);
            !set.is_empty()
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_unique_local_volume_roots_fold_into_win32_paths() {
        let mut drives = vec![(r"\Device\HarddiskVolume1".to_owned(), 'C')];
        let path = r"\Device\HarddiskVolume1\Demo\app.exe";
        assert_eq!(drive_path(path, &drives).unwrap(), r"C:\Demo\app.exe");
        for other in [
            r"\Device\HarddiskVolume10\Demo\app.exe",
            r"\Device\Mup\share\app.exe",
            r"D:\Demo\app.exe",
        ] {
            assert!(drive_path(other, &drives).is_none());
        }
        drives.push((drives[0].0.clone(), 'D'));
        assert!(drive_path(path, &drives).is_none());
    }
    #[test]
    fn recycled_pid_and_dead_process() {
        let mut cache = Cache::default();
        let item = |created, exited| Lifetime {
            process: Process {
                pid: 0xfffffff0,
                created,
                path: created.to_string(),
            },
            exited,
        };
        cache.update(vec![item(10, None), item(10, Some(13)), item(50, None)]);
        assert_eq!(cache.resolve(0xfffffff0, 12).path, "10");
        assert_eq!(cache.resolve(0xfffffff0, 14).created, 0);
        assert_eq!(cache.resolve(0xfffffff0, 51).path, "50");
    }
    #[test]
    fn self_attributed_by_creation_and_path() {
        let me = lookup(std::process::id()).unwrap();
        assert!(!me.path.is_empty() && me.created > UNIX_BASE);
    }
}
