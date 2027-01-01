//! Wake a waiting desktop window when talk state, an asset spec, or Omi's place changes.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Condvar, Mutex};
use std::time::Duration;

struct Gate {
    seq: AtomicU64,
    lock: Mutex<()>,
    cv: Condvar,
}

impl Gate {
    const fn new() -> Self {
        Self {
            seq: AtomicU64::new(0),
            lock: Mutex::new(()),
            cv: Condvar::new(),
        }
    }

    fn bump(&self) -> u64 {
        let next = self.seq.fetch_add(1, Ordering::SeqCst) + 1;
        let _guard = self.lock.lock().expect("watch");
        self.cv.notify_all();
        next
    }

    fn current(&self) -> u64 {
        self.seq.load(Ordering::SeqCst)
    }

    fn wait_after(&self, seen: u64, timeout: Duration) -> u64 {
        let guard = self.lock.lock().expect("watch");
        if self.current() != seen {
            return self.current();
        }
        let _ = self.cv.wait_timeout(guard, timeout).expect("watch");
        self.current()
    }
}

static STATE: Gate = Gate::new();
static ASSET: Gate = Gate::new();
static OMI: Gate = Gate::new();
static MIC: Gate = Gate::new();

pub fn bump_mic() {
    MIC.bump();
}

pub fn mic_seq() -> u64 {
    MIC.current()
}

pub fn wait_mic(seen: u64) -> u64 {
    MIC.wait_after(seen, Duration::from_secs(25))
}

pub fn bump_state() {
    STATE.bump();
}

pub fn state_seq() -> u64 {
    STATE.current()
}

pub fn wait_state(seen: u64) -> u64 {
    STATE.wait_after(seen, Duration::from_secs(25))
}

pub fn wait_state_for(seen: u64, timeout: Duration) -> u64 {
    STATE.wait_after(seen, timeout)
}

pub fn bump_asset() {
    ASSET.bump();
}

pub fn asset_seq() -> u64 {
    ASSET.current()
}

pub fn wait_asset(seen: u64) -> u64 {
    ASSET.wait_after(seen, Duration::from_secs(25))
}

pub fn bump_omi() {
    OMI.bump();
}

pub fn omi_seq() -> u64 {
    OMI.current()
}

pub fn wait_omi(seen: u64) -> u64 {
    OMI.wait_after(seen, Duration::from_secs(25))
}
