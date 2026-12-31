use rustwire_core::Bytes;
use std::{
    io,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

#[derive(Clone, Copy, Debug)]
pub(super) struct Reading {
    pub wall: Duration,
    pub awake: Duration,
}

impl Reading {
    pub fn now() -> io::Result<Self> {
        let mut elapsed = libc::timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        if unsafe { libc::clock_gettime(libc::CLOCK_UPTIME_RAW, &mut elapsed) } != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self {
            wall: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_err(io::Error::other)?,
            awake: Duration::new(elapsed.tv_sec as u64, elapsed.tv_nsec as u32),
        })
    }

    pub fn since(self, previous: Self) -> Option<Duration> {
        let wall = self.wall.checked_sub(previous.wall)?;
        let awake = self.awake.checked_sub(previous.awake)?;
        ((Duration::from_millis(300)..=Duration::from_millis(1750)).contains(&awake)
            && wall.abs_diff(awake) <= Duration::from_millis(100))
        .then_some(awake)
    }
}

pub(super) fn rate(before: Bytes, after: Bytes, elapsed: Duration) -> Option<Bytes> {
    let nanos = elapsed.as_nanos();
    let per_second = |delta: u64| {
        let value = (u128::from(delta) * 1_000_000_000 + nanos / 2).checked_div(nanos)?;
        u64::try_from(value).ok()
    };
    Some(Bytes {
        rx: per_second(after.rx.checked_sub(before.rx)?)?,
        tx: per_second(after.tx.checked_sub(before.tx)?)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sleep_stalls_and_clock_changes_break_continuity() {
        let previous = Reading {
            wall: Duration::from_secs(100),
            awake: Duration::from_secs(10),
        };
        for (wall_ms, awake_ms) in [
            (0, 1000),
            (1000, 500),
            (2000, 2000),
            (200, 200),
            (1100, 1400),
        ] {
            let next = Reading {
                wall: previous.wall + Duration::from_millis(wall_ms),
                awake: previous.awake + Duration::from_millis(awake_ms),
            };
            assert!(next.since(previous).is_none());
        }
        let next = Reading {
            wall: previous.wall + Duration::from_millis(1252),
            awake: previous.awake + Duration::from_millis(1250),
        };
        let elapsed = next.since(previous).unwrap();
        assert_eq!(
            rate(Bytes::default(), Bytes { rx: 2500, tx: 0 }, elapsed),
            Some(Bytes { rx: 2000, tx: 0 })
        );
        assert!(
            rate(
                Bytes::default(),
                Bytes {
                    rx: u64::MAX,
                    tx: 0
                },
                Duration::from_millis(800)
            )
            .is_none()
        );
    }
}
