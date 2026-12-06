//! Bounded driver processes, cancellation, and source identity checks.

use std::{
    path::Path,
    process::{Child, Command, Stdio},
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::{Duration, Instant},
};

use crate::{TaskError, TaskResult};

/// How much of a failed command's standard error its error message repeats.
const STDERR_TAIL_BYTES: usize = 2 * 1024;

static INTERRUPTED: AtomicBool = AtomicBool::new(false);

/// Whether SIGINT or SIGTERM arrived since [`Signals::install`].
pub(super) fn interrupted() -> bool {
    INTERRUPTED.load(Ordering::Relaxed)
}

/// Fails once a cancellation signal has arrived. With handlers installed the
/// signal no longer ends the process, so long sequences call this between
/// steps instead of starting the next one.
pub(super) fn check_interrupted() -> TaskResult<()> {
    if interrupted() {
        return Err(TaskError("campaign interrupted".into()));
    }
    Ok(())
}

extern "C" fn interrupt(_: libc::c_int) {
    INTERRUPTED.store(true, Ordering::Relaxed);
}

/// Turns SIGINT and SIGTERM into a flag for as long as the guard lives.
///
/// The default action ends the process at once, and everything it started in
/// another process group or in a container keeps running. Holding the guard
/// lets the owner stop those first and record why it stopped.
pub(super) struct Signals {
    previous: Vec<(i32, libc::sigaction)>,
}

impl Signals {
    pub fn install() -> TaskResult<Self> {
        INTERRUPTED.store(false, Ordering::Relaxed);
        let mut signals = Self {
            previous: Vec::new(),
        };
        for signal in [libc::SIGINT, libc::SIGTERM] {
            // A zeroed sigaction is initialized before registration; the handler only writes an atomic.
            let mut action: libc::sigaction = unsafe { std::mem::zeroed() };
            action.sa_sigaction = interrupt as *const () as usize;
            unsafe {
                libc::sigemptyset(&mut action.sa_mask);
            }
            let mut previous = unsafe { std::mem::zeroed() };
            if unsafe { libc::sigaction(signal, &action, &mut previous) } != 0 {
                return Err(TaskError(format!(
                    "cannot install build cancellation handler: {}",
                    std::io::Error::last_os_error()
                )));
            }
            signals.previous.push((signal, previous));
        }
        Ok(signals)
    }
}

impl Drop for Signals {
    fn drop(&mut self) {
        for (signal, previous) in &self.previous {
            if unsafe { libc::sigaction(*signal, previous, std::ptr::null_mut()) } != 0 {
                eprintln!(
                    "cannot restore cancellation handler: {}",
                    std::io::Error::last_os_error()
                );
            }
        }
    }
}

/// Runs a command to completion and returns its trimmed standard output.
///
/// A failure names the program and repeats the end of its standard error.
/// The whole command is not printed: its debug form includes explicitly set
/// environment values, and some callers pass fixture credentials that way.
pub(super) fn output(command: &mut Command) -> TaskResult<String> {
    let program = command.get_program().to_string_lossy().into_owned();
    let result = match command.output() {
        Ok(result) => result,
        Err(error) => return Err(TaskError(format!("cannot start {program}: {error}"))),
    };
    if !result.status.success() {
        let detail = stderr_tail(&result.stderr);
        return Err(TaskError(if detail.is_empty() {
            format!("{program} failed with {}", result.status)
        } else {
            format!("{program} failed with {}: {detail}", result.status)
        }));
    }
    match String::from_utf8(result.stdout) {
        Ok(value) => Ok(value.trim().into()),
        Err(error) => Err(TaskError(format!(
            "{program} returned invalid UTF-8: {error}"
        ))),
    }
}

/// The last [`STDERR_TAIL_BYTES`] of a command's standard error as trimmed
/// text, starting on a character boundary.
pub(super) fn stderr_tail(stderr: &[u8]) -> String {
    let mut start = stderr.len().saturating_sub(STDERR_TAIL_BYTES);
    // 0b10xxxxxx continues a UTF-8 sequence that began before the cut.
    while start < stderr.len() && stderr[start] & 0xC0 == 0x80 {
        start += 1;
    }
    String::from_utf8_lossy(&stderr[start..]).trim().to_owned()
}

/// Clean commits make every profile reproducible without copying private files.
pub(super) fn revision(root: &Path) -> TaskResult<String> {
    let status = output(
        Command::new("git")
            .args(["status", "--porcelain", "--untracked-files=normal"])
            .current_dir(root),
    )?;
    if !status.is_empty() {
        return Err(TaskError(
            "optimization requires a clean committed checkout".into(),
        ));
    }
    crate::eu5_web::require_pinned_checkout(root)?;
    output(
        Command::new("git")
            .args(["rev-parse", "HEAD"])
            .current_dir(root),
    )
}

/// Runs a campaign driver until it exits, its deadline passes, or a
/// cancellation signal arrives, and kills the driver's process group in every
/// case: its server must never remain running.
#[cfg(unix)]
pub(super) fn bounded(command: &mut Command, timeout_seconds: u64) -> TaskResult<()> {
    bounded_until(command, timeout_seconds, &interrupted)
}

/// [`bounded`] with the cancellation check supplied by the caller, so a test
/// can cancel one driver without setting the process-wide flag that every
/// other running test reads.
#[cfg(unix)]
pub(super) fn bounded_until(
    command: &mut Command,
    timeout_seconds: u64,
    cancelled: &dyn Fn() -> bool,
) -> TaskResult<()> {
    use std::os::unix::process::CommandExt;
    command.process_group(0).stdin(Stdio::null());
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(error) => return Err(TaskError(format!("cannot start campaign driver: {error}"))),
    };
    let deadline = Instant::now() + Duration::from_secs(timeout_seconds);
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => {
                terminate_group(child.id())?;
                return Ok(());
            }
            Ok(Some(status)) => {
                terminate_group(child.id())?;
                return Err(TaskError(format!("campaign driver failed with {status}")));
            }
            // The driver has its own process group, so a signal sent to this
            // process or its group never reaches the driver by itself.
            Ok(None) if cancelled() => {
                return Err(TaskError(format!(
                    "campaign interrupted; {}",
                    stop_driver(&mut child)
                )));
            }
            Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(100)),
            result => {
                return Err(TaskError(format!(
                    "driver timeout or wait failure: {result:?}; {}",
                    stop_driver(&mut child)
                )));
            }
        }
    }
}

/// Kills a running driver with its process group, reaps it, and describes
/// each cleanup step for the error that reports why it was stopped.
#[cfg(unix)]
fn stop_driver(child: &mut Child) -> String {
    // Signal only the group created for this driver, never an existing service.
    let signal = terminate_group(child.id());
    let kill_result = child.kill();
    let wait_result = child.wait();
    format!("group cleanup={signal:?}; child cleanup={kill_result:?}; reap={wait_result:?}")
}

#[cfg(unix)]
fn terminate_group(child_id: u32) -> TaskResult<()> {
    let pid = match i32::try_from(child_id) {
        Ok(pid) => pid,
        Err(error) => return Err(TaskError(format!("invalid child process ID: {error}"))),
    };
    // The child starts a fresh process group; this never addresses a preexisting service.
    let result = unsafe { libc::kill(-pid, libc::SIGKILL) };
    if result == 0 {
        return Ok(());
    }
    let error = std::io::Error::last_os_error();
    if error.raw_os_error() == Some(libc::ESRCH) {
        Ok(())
    } else {
        Err(TaskError(format!(
            "cannot clean up driver process group: {error}"
        )))
    }
}
