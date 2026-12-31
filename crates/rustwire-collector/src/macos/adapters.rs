use super::interval::{Reading, rate};
use rustwire_core::{Bytes, Interface};
use std::{collections::HashMap, ffi::CStr, io, ptr};

#[derive(Clone, Debug, PartialEq, Eq)]
struct Device {
    index: u64,
    name: String,
    link_type: u8,
    changed: (i32, i32),
    counters: Bytes,
}

impl Device {
    fn matches(&self, previous: &Self) -> bool {
        self.index == previous.index
            && self.name == previous.name
            && self.link_type == previous.link_type
            && self.changed == previous.changed
    }
}

#[derive(Default)]
pub struct AdapterMonitor {
    previous: HashMap<u64, Device>,
    measured: Option<Reading>,
}

impl AdapterMonitor {
    pub fn sample(&mut self) -> io::Result<Vec<Interface>> {
        let result = devices().and_then(|values| Ok((values, Reading::now()?)));
        match result {
            Ok((values, reading)) => Ok(self.update(values, reading)),
            Err(error) => {
                *self = Self::default();
                Err(error)
            }
        }
    }

    fn update(&mut self, values: Vec<Device>, reading: Reading) -> Vec<Interface> {
        let elapsed = self
            .measured
            .replace(reading)
            .and_then(|time| reading.since(time));
        let mut interfaces = Vec::with_capacity(values.len());
        let mut next = HashMap::with_capacity(values.len());
        for device in values {
            let speed = self
                .previous
                .get(&device.index)
                .filter(|before| device.matches(before))
                .and_then(|before| rate(before.counters, device.counters, elapsed?));
            let ethernet = device.link_type == 6 && device.name.starts_with("en");
            interfaces.push(Interface {
                luid: device.index,
                name: device.name.clone(),
                physical: ethernet,
                bytes: speed.unwrap_or_default(),
                valid: speed.is_some(),
            });
            next.insert(device.index, device);
        }
        self.previous = next;
        interfaces.sort_by_key(|nic| (!nic.physical, nic.luid));
        interfaces
    }
}

fn devices() -> io::Result<Vec<Device>> {
    let mut query = [
        libc::CTL_NET,
        libc::PF_LINK,
        libc::NETLINK_GENERIC,
        libc::IFMIB_IFALLDATA,
        0,
        libc::IFDATA_GENERAL,
    ];
    let read = |mib: &mut [libc::c_int], buffer: *mut libc::c_void, length: &mut usize| {
        let status = unsafe {
            libc::sysctl(
                mib.as_mut_ptr(),
                mib.len() as u32,
                buffer,
                length,
                ptr::null_mut(),
                0,
            )
        };
        if status == 0 {
            Ok(())
        } else {
            Err(io::Error::last_os_error())
        }
    };
    let stride = size_of::<libc::ifmibdata>();
    for _ in 0..3 {
        let mut length = 0;
        read(&mut query, ptr::null_mut(), &mut length)?;
        if length == 0 || length > 65536 * stride {
            return Err(io::Error::from(io::ErrorKind::InvalidData));
        }
        let mut entries =
            vec![unsafe { std::mem::zeroed::<libc::ifmibdata>() }; length.div_ceil(stride)];
        length = size_of_val(entries.as_slice());
        match read(&mut query, entries.as_mut_ptr().cast(), &mut length) {
            Err(error) if error.raw_os_error() == Some(libc::ENOMEM) => continue,
            result => result?,
        }
        if !length.is_multiple_of(stride) || length / stride > entries.len() {
            return Err(io::Error::from(io::ErrorKind::InvalidData));
        }
        let mut devices = Vec::new();
        for entry in &entries[..length / stride] {
            if entry.ifmd_flags & libc::IFF_UP as u32 == 0 {
                continue;
            }
            let name = entry.ifmd_name.map(|byte| byte as u8);
            let name = CStr::from_bytes_until_nul(&name).map_err(|_| io::ErrorKind::InvalidData)?;
            let index = unsafe { libc::if_nametoindex(name.as_ptr()) };
            if index == 0 {
                continue;
            }
            let stats = entry.ifmd_data;
            devices.push(Device {
                index: u64::from(index),
                name: name
                    .to_str()
                    .map_err(|_| io::ErrorKind::InvalidData)?
                    .to_owned(),
                link_type: stats.ifi_type,
                changed: (stats.ifi_lastchange.tv_sec, stats.ifi_lastchange.tv_usec),
                counters: Bytes {
                    rx: stats.ifi_ibytes,
                    tx: stats.ifi_obytes,
                },
            });
        }
        return Ok(devices);
    }
    Err(io::Error::from(io::ErrorKind::WouldBlock))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn adapter_deltas_track_real_intervals_and_do_not_cross_gaps() {
        let mut monitor = AdapterMonitor::default();
        let mut device = Device {
            index: 3,
            name: "utun3".into(),
            link_type: 1,
            changed: (1, 0),
            counters: Bytes {
                rx: u64::from(u32::MAX) - 9,
                tx: 100,
            },
        };
        let reading = |millis| Reading {
            wall: Duration::from_millis(millis),
            awake: Duration::from_millis(millis),
        };
        assert!(!monitor.update(vec![device.clone()], reading(0))[0].valid);
        device.counters.rx += 500;
        let active = monitor.update(vec![device.clone()], reading(1250));
        assert!(active[0].valid && !active[0].physical);
        assert_eq!(active[0].bytes, Bytes { rx: 400, tx: 0 });
        let idle = monitor.update(vec![device.clone()], reading(2250));
        assert!(idle[0].valid && idle[0].bytes == Bytes::default());
        device.counters.tx -= 1;
        assert!(!monitor.update(vec![device.clone()], reading(3250))[0].valid);
        device.name = "lo0".into();
        assert!(!monitor.update(vec![device.clone()], reading(4250))[0].valid);
        device.changed.0 += 1;
        assert!(!monitor.update(vec![device.clone()], reading(5250))[0].valid);
        assert!(!monitor.update(vec![device.clone()], reading(9250))[0].valid);
        assert!(monitor.update(Vec::new(), reading(10250)).is_empty());
        assert!(!monitor.update(vec![device], reading(11250))[0].valid);
    }
}
