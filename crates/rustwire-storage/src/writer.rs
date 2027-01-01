//! Writer-only timing. No reader, SQLite or formatting work from the busy handler.
use rusqlite::{Connection, Error, ffi};
use std::{
    cell::Cell,
    thread,
    time::{Duration, Instant},
};

// SQLite calls the handler synchronously on the calling thread. Measure deltas
// around an individual write, not across threads or across the connection's life.
thread_local! {
    static WAIT: Cell<Duration> = const { Cell::new(Duration::ZERO) };
}

pub(super) fn waited() -> Duration {
    WAIT.get()
}

fn sleep(delay: Duration) {
    let started = Instant::now();
    thread::sleep(delay);
    WAIT.set(waited().saturating_add(started.elapsed()));
}

// Keep the bundled SQLite busy_timeout(2000) schedule, including its partial
// final sleep. SQLite can skip the handler to avoid a lock deadlock.
fn delay(attempt: i32) -> Option<u64> {
    const STEPS: [u64; 11] = [1, 2, 5, 10, 15, 20, 25, 25, 25, 50, 50];
    let n = usize::try_from(attempt).ok()?;
    if let Some(ms) = STEPS.get(n) {
        return Some(*ms);
    }
    let spent = STEPS.iter().sum::<u64>() + (n - STEPS.len()) as u64 * 100;
    (spent < 2000).then(|| (2000 - spent).min(100))
}

pub(super) fn wait_for_lock(attempt: i32) -> bool {
    let Some(ms) = delay(attempt) else {
        return false;
    };
    sleep(Duration::from_millis(ms));
    true
}

#[derive(Default, Clone, Copy)]
pub struct BatchTiming {
    pub retries: u64,
    pub commit_retries: u64,
    pub commit: Duration,
    pub lock_wait: Duration,
    pub commit_lock_wait: Duration,
}

impl BatchTiming {
    // Share the retry budget between safe transaction restarts and COMMIT.
    pub(super) fn backoff(&mut self, started: Instant) -> bool {
        if self.retries >= 5 || started.elapsed() >= Duration::from_secs(10) {
            return false;
        }
        let ms = 25 << self.retries;
        self.retries += 1;
        sleep(Duration::from_millis(ms));
        true
    }

    pub(super) fn commit(&mut self, db: &Connection, started: Instant) -> rusqlite::Result<()> {
        let at = Instant::now();
        let locks = waited();
        // A reader can stop COMMIT after all SQL has run. Plain SQLITE_BUSY
        // with a still-open transaction permits retrying *only* COMMIT.
        // Never replay a write on IOERR, FULL, an extended code or lost state.
        let result = loop {
            let attempt = db.execute_batch("COMMIT");
            if matches!(&attempt, Err(Error::SqliteFailure(e, _)) if e.extended_code.get() == ffi::SQLITE_BUSY)
                && !db.is_autocommit()
                && self.backoff(started)
            {
                self.commit_retries += 1;
                continue;
            }
            break attempt;
        };
        self.commit += at.elapsed();
        self.commit_lock_wait += waited().saturating_sub(locks);
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn keep_sqlite_wait_budget_and_limit_retries() {
        assert_eq!((0..).map_while(delay).sum::<u64>(), 2000);
        assert_eq!(delay(-1), None);
        assert_eq!(delay(i32::MAX), None);
        let mut t = BatchTiming::default();
        assert!(!t.backoff(Instant::now() - Duration::from_secs(11)));
        assert_eq!(t.retries, 0);
        t.retries = 5;
        assert!(!t.backoff(Instant::now()));
    }
}
