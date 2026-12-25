//! Ownership belongs to a terminal-facing process, including all its session switches.
use std::io::{self, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Once;

pub(super) const SAVE: &str = "\x1b[22;0t";
// Clear stale titles on hosts without a title stack. On supporting hosts the pop
// then restores the original window AND icon labels, including their defaults.
pub(super) const RESTORE: &str = "\x1b]0;\x07\x1b[23;0t";

#[derive(Default)]
struct Ownership(AtomicBool);

impl Ownership {
    fn begin(&self, stdout: &mut dyn Write) -> io::Result<()> {
        if !self.0.swap(true, Ordering::SeqCst) {
            stdout.write_all(SAVE.as_bytes())?;
            stdout.flush()?;
        }
        Ok(())
    }

    fn finish(&self) -> bool {
        self.0.swap(false, Ordering::SeqCst)
    }
}

static OWNERSHIP: Ownership = Ownership(AtomicBool::new(false));
static REGISTER: Once = Once::new();

// process::exit skips Rust destructors. This also covers failures resolving a
// reconnect destination before the next client gets to its startup cleanup.
extern "C" fn restore_on_exit() {
    if OWNERSHIP.finish() {
        let mut stdout = io::stdout();
        let _ = stdout.write_all(super::EXIT_ALTERNATE_SCREEN.as_bytes());
        let _ = stdout.write_all(RESTORE.as_bytes());
        let _ = stdout.flush();
    }
}

pub(super) fn begin(stdout: &mut dyn Write) -> io::Result<()> {
    let mut registered = true;
    REGISTER.call_once(|| {
        // The callback has static lifetime and never unwinds across the C ABI.
        registered = unsafe { libc::atexit(restore_on_exit) } == 0;
    });
    if !registered {
        return Err(io::Error::other(
            "could not register terminal title cleanup",
        ));
    }
    OWNERSHIP.begin(stdout)
}

// Explicit teardown already includes RESTORE; prevent another pop at exit.
pub(super) fn disarm() {
    OWNERSHIP.finish();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn switches_preserve_one_baseline_and_final_cleanup_consumes_it_once() {
        let ownership = Ownership::default();
        let mut output = Vec::new();
        for _ in 0..4 {
            ownership.begin(&mut output).unwrap();
        }
        assert_eq!(output, SAVE.as_bytes());
        assert!(ownership.finish());
        assert!(!ownership.finish());
        ownership.begin(&mut output).unwrap();
        assert_eq!(output, SAVE.repeat(2).as_bytes());
        assert!(ownership.finish());
    }

    #[test]
    fn failure_before_ownership_does_not_pop_an_existing_title() {
        assert!(!Ownership::default().finish());
    }

    #[test]
    fn exit_callback_fixture() {
        let Ok(mode) = std::env::var("ZELLIJ_TITLE_EXIT_FIXTURE") else {
            return;
        };
        if mode != "unowned" {
            let mut stdout = io::stdout();
            begin(&mut stdout).unwrap();
            begin(&mut stdout).unwrap(); // a session switch must not push again
            stdout
                .write_all(b"\x1b[?1049h\x1b]0;Tessera fixture\x07")
                .unwrap();
            if mode == "explicit" {
                disarm();
                stdout
                    .write_all(
                        super::super::terminal_teardown_message("bye", 20, false, false).as_bytes(),
                    )
                    .unwrap();
            }
            stdout.flush().unwrap();
        }
        std::process::exit(7);
    }

    #[test]
    fn controlled_process_exits_restore_once_and_only_after_ownership_begins() {
        for mode in ["unowned", "owned", "explicit"] {
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "terminal_title::tests::exit_callback_fixture",
                    "--nocapture",
                ])
                .env("ZELLIJ_TITLE_EXIT_FIXTURE", mode)
                .output()
                .unwrap();
            assert_eq!(output.status.code(), Some(7));
            let stdout = String::from_utf8(output.stdout).unwrap();
            let expected = usize::from(mode != "unowned");
            assert_eq!(stdout.matches(SAVE).count(), expected, "{mode}: {stdout:?}");
            assert_eq!(
                stdout.matches(RESTORE).count(),
                expected,
                "{mode}: {stdout:?}"
            );
            if expected != 0 {
                assert!(
                    stdout.find(super::super::EXIT_ALTERNATE_SCREEN).unwrap()
                        < stdout.find(RESTORE).unwrap()
                );
            }
        }
    }
}
