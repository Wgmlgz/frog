use serde::Serialize;
use tauri::AppHandle;

#[cfg(any(target_os = "linux", target_os = "macos"))]
use tauri_plugin_autostart::ManagerExt;

#[derive(Serialize)]
pub(crate) struct StartupSettings {
    open_at_login: Option<bool>,
    receiver_at_boot: Option<bool>,
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(crate) fn open_at_login(app: &AppHandle) -> Result<bool, String> {
    app.autolaunch()
        .is_enabled()
        .map_err(|error| error.to_string())
}

#[cfg(target_os = "windows")]
pub(crate) fn open_at_login(_app: &AppHandle) -> Result<bool, String> {
    windows_login::enabled().map_err(|error| error.to_string())
}

#[tauri::command]
pub(crate) async fn startup_settings(app: AppHandle) -> Result<StartupSettings, String> {
    #[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
    let open_at_login = Some(open_at_login(&app)?);
    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
    let open_at_login = {
        let _ = &app;
        None
    };

    #[cfg(target_os = "windows")]
    let receiver_at_boot = Some(windows_task(&app, "status").await?.trim() == "true");
    #[cfg(not(target_os = "windows"))]
    let receiver_at_boot = None;

    Ok(StartupSettings {
        open_at_login,
        receiver_at_boot,
    })
}

#[tauri::command]
pub(crate) async fn set_open_at_login(app: AppHandle, enabled: bool) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        let _ = app;
        windows_login::set_enabled(enabled).map_err(|error| error.to_string())
    }
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    {
        let launch = app.autolaunch();
        let result = if enabled {
            launch.enable()
        } else {
            launch.disable()
        };
        result.map_err(|error| error.to_string())
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
    {
        let _ = (app, enabled);
        Err("Login startup is available on desktop Frog".into())
    }
}

#[tauri::command]
pub(crate) async fn set_receiver_at_boot(app: AppHandle, enabled: bool) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        windows_task(&app, if enabled { "enable" } else { "disable" }).await?;
        if !enabled {
            crate::devices::computer_peer::start_saved(app).await;
        }
        Ok(())
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (app, enabled);
        Err("Starting the receiver before sign-in is available on Windows".into())
    }
}

#[cfg(target_os = "windows")]
async fn windows_task(app: &AppHandle, operation: &str) -> Result<String, String> {
    use base64::{engine::general_purpose::STANDARD, Engine};
    use std::time::Duration;
    use tokio::{process::Command, time::timeout};

    let script = include_str!("windows_boot_receiver.ps1");
    let script_utf16: Vec<_> = script.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let executable = std::env::current_exe().map_err(|error| error.to_string())?;
    let token_path = crate::devices::computer_peer::token_path(app)?;
    let mut command = Command::new("powershell.exe");
    command
        .creation_flags(0x08000000) // CREATE_NO_WINDOW
        .args(["-NoProfile", "-NonInteractive", "-EncodedCommand"])
        .arg(STANDARD.encode(script_utf16))
        .env("FROG_BOOT_OPERATION", operation)
        .env("FROG_BOOT_EXECUTABLE", executable)
        .env("FROG_BOOT_TOKEN_PATH", token_path)
        .kill_on_drop(true);
    let output = timeout(Duration::from_secs(20), command.output())
        .await
        .map_err(|_| "Windows Task Scheduler did not respond".to_string())?
        .map_err(|error| error.to_string())?;
    if !output.status.success() {
        let detail = String::from_utf8_lossy(&output.stderr);
        if detail.contains("Access is denied") || detail.contains("0x80070005") {
            return Err(
                "Run Frog as administrator to change the Windows boot receiver setting".into(),
            );
        }
        return Err(format!("Windows Task Scheduler: {}", detail.trim()));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

#[cfg(target_os = "windows")]
mod windows_login {
    use std::{env, io};
    use winreg::{
        enums::{HKEY_CURRENT_USER, KEY_SET_VALUE},
        RegKey,
    };

    const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
    const APPROVED: &str =
        r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
    const NAME: &str = "Frog";

    fn command() -> io::Result<String> {
        Ok(format!(r#""{}""#, env::current_exe()?.display()))
    }

    fn remove_value(root: &RegKey, path: &str) -> io::Result<()> {
        match root
            .open_subkey_with_flags(path, KEY_SET_VALUE)
            .and_then(|key| key.delete_value(NAME))
        {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error),
        }
    }

    pub(super) fn enabled() -> io::Result<bool> {
        let root = RegKey::predef(HKEY_CURRENT_USER);
        let value: String = match root.open_subkey(RUN).and_then(|key| key.get_value(NAME)) {
            Ok(value) => value,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
            Err(error) => return Err(error),
        };
        if !value.eq_ignore_ascii_case(&command()?) {
            return Ok(false);
        }
        // Task Manager records a nonzero timestamp when a startup item is disabled.
        match root
            .open_subkey(APPROVED)
            .and_then(|key| key.get_raw_value(NAME))
        {
            Ok(value) => Ok(
                value.bytes.len() < 8 || value.bytes.iter().rev().take(8).all(|byte| *byte == 0)
            ),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(true),
            Err(error) => Err(error),
        }
    }

    pub(super) fn set_enabled(enabled: bool) -> io::Result<()> {
        let root = RegKey::predef(HKEY_CURRENT_USER);
        if enabled {
            remove_value(&root, APPROVED)?;
            root.create_subkey(RUN)?.0.set_value(NAME, &command()?)
        } else {
            remove_value(&root, RUN)
        }
    }
}
