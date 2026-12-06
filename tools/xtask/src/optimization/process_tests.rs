//! Command error text and driver cancellation, on synthetic shell children.

use std::{
    io::Read,
    process::Command,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use super::process;

#[test]
fn failed_command_names_the_program_and_repeats_its_standard_error() {
    let failure = process::output(Command::new("sh").args(["-c", "echo boom >&2; exit 3"]));
    let message = match failure {
        Ok(output) => format!("unexpected success: {output}"),
        Err(error) => error.to_string(),
    };
    assert!(
        message.starts_with("sh failed with exit status: 3"),
        "{message}"
    );
    assert!(message.ends_with(": boom"), "{message}");

    let silent = process::output(Command::new("sh").args(["-c", "exit 4"]));
    assert_eq!(
        silent.map_err(|error| error.to_string()),
        Err("sh failed with exit status: 4".to_owned())
    );
}

/// Explicitly set environment values can be fixture credentials, so an error
/// must not print them, whether the command ran or could not start.
#[test]
fn command_errors_never_repeat_environment_values() {
    let mut failing = Command::new("sh");
    failing
        .args(["-c", "exit 5"])
        .env("SYNTHETIC_FIXTURE_VALUE", "synthetic-value-kept-private");
    let mut missing = Command::new("/nonexistent/cyhdev-synthetic-program");
    missing.env("SYNTHETIC_FIXTURE_VALUE", "synthetic-value-kept-private");
    for command in [&mut failing, &mut missing] {
        let message = match process::output(command) {
            Ok(output) => format!("unexpected success: {output}"),
            Err(error) => error.to_string(),
        };
        assert!(
            !message.contains("synthetic-value-kept-private"),
            "{message}"
        );
        assert!(!message.contains("SYNTHETIC_FIXTURE_VALUE"), "{message}");
    }
}

#[test]
fn standard_error_tail_is_bounded_and_starts_on_a_character() {
    assert_eq!(process::stderr_tail(b"  warning\n"), "warning");
    assert_eq!(process::stderr_tail(b""), "");
    // 3000 two-byte characters, so the 2 KiB cut lands inside the text.
    let long = "é".repeat(3000);
    let tail = process::stderr_tail(long.as_bytes());
    assert_eq!(tail.len(), 2048);
    assert!(tail.chars().all(|character| character == 'é'));
    // One byte appended moves the cut onto the second byte of a character: the
    // tail skips that byte instead of opening with a replacement character.
    let shifted = format!("{long}a");
    let tail = process::stderr_tail(shifted.as_bytes());
    assert_eq!(tail, format!("{}a", "é".repeat(1023)));
}

/// The driver runs in its own process group, so the signal that cancels the
/// campaign never reaches it; the campaign has to kill that group itself.
///
/// The driver and its background child both hold the write end of a pipe.
/// Reading that pipe to its end proves no member of the group survived: it
/// returns only when every holder has exited, and unlike probing the group
/// with a signal it does not depend on when a parent reaps the dead children.
#[cfg(unix)]
#[test]
fn cancellation_kills_the_whole_driver_group() -> Result<(), Box<dyn std::error::Error>> {
    let (mut held_open, writer) = std::io::pipe()?;
    let mut driver = Command::new("sh");
    driver.args(["-c", "sleep 30 & wait"]).stdout(writer);
    let cancelled = Arc::new(AtomicBool::new(false));
    let trigger = {
        let cancelled = Arc::clone(&cancelled);
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(200));
            cancelled.store(true, Ordering::Relaxed);
        })
    };
    let started = Instant::now();
    let outcome = process::bounded_until(&mut driver, 30, &|| cancelled.load(Ordering::Relaxed));
    let stopped_after = started.elapsed();
    if trigger.join().is_err() {
        return Err("the cancelling thread panicked".into());
    }
    let message = match outcome {
        Ok(()) => return Err("a cancelled driver must be an error".into()),
        Err(error) => error.to_string(),
    };
    assert!(message.starts_with("campaign interrupted"), "{message}");
    assert!(stopped_after < Duration::from_secs(2), "{stopped_after:?}");

    // The command keeps its own copy of the write end until it is dropped.
    drop(driver);
    let mut rest = Vec::new();
    held_open.read_to_end(&mut rest)?;
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "a member of the driver group outlived the cancellation"
    );
    Ok(())
}

#[cfg(unix)]
#[test]
fn uncancelled_driver_still_ends_by_exit_or_deadline() {
    let never = || false;
    let mut success = Command::new("sh");
    success.args(["-c", "exit 0"]);
    assert!(process::bounded_until(&mut success, 5, &never).is_ok());
    let mut slow = Command::new("sh");
    slow.args(["-c", "sleep 5"]);
    let started = Instant::now();
    let message = match process::bounded_until(&mut slow, 1, &never) {
        Ok(()) => String::new(),
        Err(error) => error.to_string(),
    };
    assert!(message.starts_with("driver timeout"), "{message}");
    assert!(started.elapsed() < Duration::from_secs(4));
}
