use anyhow::{Context, Result};
use std::io::Read;
use std::os::unix::process::CommandExt;
use std::process::{Command, ExitStatus, Output, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::thread;
use std::time::Duration;

static GENERATION: AtomicU64 = AtomicU64::new(0);
static ACTIVE: AtomicU64 = AtomicU64::new(0);

fn children() -> &'static Mutex<Vec<u32>> {
    static CHILDREN: OnceLock<Mutex<Vec<u32>>> = OnceLock::new();
    CHILDREN.get_or_init(|| Mutex::new(Vec::new()))
}

/// Mark the reply that is running now. A later interrupt makes this reply stale.
pub fn begin() {
    ACTIVE.store(GENERATION.load(Ordering::SeqCst), Ordering::SeqCst);
}

pub fn cancelled() -> bool {
    GENERATION.load(Ordering::SeqCst) != ACTIVE.load(Ordering::SeqCst)
}

/// Stop the reply or command that is running. Speech is cut by the caller.
pub fn interrupt() {
    GENERATION.fetch_add(1, Ordering::SeqCst);
    let pids = children().lock().expect("work children").clone();
    for pid in pids {
        if pid > 1 {
            let _ = Command::new("kill")
                .args(["-TERM", &format!("-{pid}")])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
    }
}

pub fn output(command: &mut Command) -> Result<Output> {
    command.stdin(Stdio::null());
    command.stdout(Stdio::piped());
    command.stderr(Stdio::piped());
    command.process_group(0);
    let mut child = command.spawn().context("start work")?;
    let pid = child.id();
    children().lock().expect("work children").push(pid);
    let mut stdout = child.stdout.take();
    let mut stderr = child.stderr.take();
    let out_thread = thread::spawn(move || read_pipe(stdout.take()));
    let err_thread = thread::spawn(move || read_pipe(stderr.take()));
    let status = loop {
        if cancelled() {
            let _ = Command::new("kill")
                .args(["-TERM", &format!("-{pid}")])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
            let _ = child.kill();
            let status = child.wait().context("stop interrupted work")?;
            break status;
        }
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => thread::sleep(Duration::from_millis(20)),
            Err(err) => {
                forget(pid);
                return Err(err.into());
            }
        }
    };
    forget(pid);
    let stdout = out_thread.join().unwrap_or_default();
    let stderr = err_thread.join().unwrap_or_default();
    if cancelled() {
        anyhow::bail!("interrupted");
    }
    Ok(Output {
        status,
        stdout,
        stderr,
    })
}

pub fn status(command: &mut Command) -> Result<ExitStatus> {
    Ok(output(command)?.status)
}

fn read_pipe(pipe: Option<impl Read>) -> Vec<u8> {
    let mut buf = Vec::new();
    if let Some(mut pipe) = pipe {
        let _ = pipe.read_to_end(&mut buf);
    }
    buf
}

fn forget(pid: u32) {
    children()
        .lock()
        .expect("work children")
        .retain(|held| *held != pid);
}

