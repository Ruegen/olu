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

const IN_CLOEXEC: i32 = 0x80000;
const IN_CLOSE_WRITE: u32 = 0x0000_0008;
const IN_MOVED_TO: u32 = 0x0000_0080;
const IN_CREATE: u32 = 0x0000_0100;

/// One directory watch. The caller blocks until a real file event, then reads the names.
pub struct DirWatch {
    fd: i32,
}

impl DirWatch {
    pub fn open(dir: &std::path::Path) -> std::io::Result<Self> {
        let fd = unsafe { inotify_init1(IN_CLOEXEC) };
        if fd < 0 {
            return Err(std::io::Error::last_os_error());
        }
        let path = std::ffi::CString::new(dir.as_os_str().as_encoded_bytes())
            .map_err(|_| std::io::Error::from(std::io::ErrorKind::InvalidInput))?;
        let mask = IN_CLOSE_WRITE | IN_MOVED_TO | IN_CREATE;
        if unsafe { inotify_add_watch(fd, path.as_ptr(), mask) } < 0 {
            let err = std::io::Error::last_os_error();
            unsafe { close(fd) };
            return Err(err);
        }
        Ok(Self { fd })
    }

    pub fn wait_names(&self) -> std::io::Result<Vec<String>> {
        let mut buf = [0u8; 4096];
        let n = unsafe { read(self.fd, buf.as_mut_ptr().cast(), buf.len()) };
        if n < 0 {
            return Err(std::io::Error::last_os_error());
        }
        let mut names = Vec::new();
        let mut offset = 0usize;
        let n = n as usize;
        while offset + 16 <= n {
            let len = u32::from_ne_bytes(buf[offset + 12..offset + 16].try_into().unwrap()) as usize;
            let name_start = offset + 16;
            let name_end = (name_start + len).min(n);
            let raw = &buf[name_start..name_end];
            let end = raw.iter().position(|byte| *byte == 0).unwrap_or(raw.len());
            if end > 0 {
                names.push(String::from_utf8_lossy(&raw[..end]).into_owned());
            }
            offset = name_start + len;
        }
        Ok(names)
    }
}

impl Drop for DirWatch {
    fn drop(&mut self) {
        unsafe { close(self.fd) };
    }
}

unsafe extern "C" {
    fn inotify_init1(flags: i32) -> i32;
    fn inotify_add_watch(fd: i32, pathname: *const std::ffi::c_char, mask: u32) -> i32;
    fn close(fd: i32) -> i32;
    fn read(fd: i32, buf: *mut std::ffi::c_void, count: usize) -> isize;
}
