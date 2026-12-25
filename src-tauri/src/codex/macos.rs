use objc2_app_kit::NSRunningApplication;
use objc2_foundation::NSString;
use std::{
    process::Command,
    thread,
    time::{Duration, Instant},
};

// Both Codex.app and the renamed ChatGPT.app use this identifier.
// The "codex" processes can be supervised helpers or independent CLI sessions.
const BUNDLE_ID: &str = "com.openai.codex";

fn running() -> bool {
    !NSRunningApplication::runningApplicationsWithBundleIdentifier(&NSString::from_str(BUNDLE_ID))
        .is_empty()
}

fn wait_until(mut ready: impl FnMut() -> bool, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    while !ready() {
        if Instant::now() >= deadline {
            return false;
        }
        thread::sleep(Duration::from_millis(200));
    }
    true
}

pub(super) fn stop_codex_gui_processes() -> Result<(), String> {
    let apps = NSRunningApplication::runningApplicationsWithBundleIdentifier(&NSString::from_str(
        BUNDLE_ID,
    ));
    for app in apps.iter() {
        if !app.terminate() && !app.isTerminated() {
            return Err("macOS declined the Codex quit request.".into());
        }
    }
    if !wait_until(|| !running(), Duration::from_secs(10)) {
        return Err("Codex did not quit within 10 seconds. Check the app for a confirmation dialog and try again.".into());
    }
    Ok(())
}

pub(super) fn start_codex_gui_if_needed() -> Result<(), String> {
    if running() {
        return Ok(());
    }
    let output = Command::new("/usr/bin/open")
        .args(["-b", BUNDLE_ID])
        .output()
        .map_err(|error| format!("Could not open Codex: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "Could not open Codex: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    if !wait_until(running, Duration::from_secs(10)) {
        return Err("Codex did not start within 10 seconds.".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quit_waits_for_exit_and_times_out_if_still_running() {
        let mut checks = 0;
        assert!(wait_until(
            || {
                checks += 1;
                checks == 2
            },
            Duration::from_secs(1)
        ));
        assert!(!wait_until(|| false, Duration::ZERO));
    }
}
