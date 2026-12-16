use serde::{Deserialize, Serialize};
use tauri::AppHandle;

#[derive(Clone, Deserialize, Serialize)]
pub(crate) struct Battery {
    pub percent: u8,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub charging: Option<bool>,
}

#[derive(Default)]
pub(super) struct Source {
    #[cfg(target_os = "android")]
    app: Option<AppHandle>,
}

impl Source {
    pub fn for_app(_app: &AppHandle) -> Self {
        Self {
            #[cfg(target_os = "android")]
            app: Some(_app.clone()),
        }
    }

    pub async fn read(&self) -> Option<Battery> {
        #[cfg(target_os = "android")]
        {
            use tauri_plugin_tv_python::TvPythonExt;
            let app = self.app.clone()?;
            let battery = tokio::task::spawn_blocking(move || {
                app.tv_python().battery_status().ok().flatten()
            })
            .await
            .ok()
            .flatten()?;
            Some(Battery {
                percent: battery.percent,
                charging: Some(battery.charging),
            })
        }
        #[cfg(target_os = "windows")]
        {
            use windows_sys::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
            let mut status = std::mem::MaybeUninit::<SYSTEM_POWER_STATUS>::uninit();
            // A successful call initializes the structure written to the supplied pointer.
            let status = unsafe {
                if GetSystemPowerStatus(status.as_mut_ptr()) == 0 {
                    return None;
                }
                status.assume_init()
            };
            (status.BatteryLifePercent <= 100
                && (status.BatteryFlag == 255 || status.BatteryFlag & 128 == 0))
                .then_some(Battery {
                    percent: status.BatteryLifePercent,
                    charging: (status.BatteryFlag != 255).then_some(status.BatteryFlag & 8 != 0),
                })
        }
        #[cfg(target_os = "macos")]
        {
            let output = tokio::time::timeout(
                std::time::Duration::from_secs(2),
                tokio::process::Command::new("/usr/bin/pmset")
                    .args(["-g", "batt"])
                    .kill_on_drop(true)
                    .output(),
            )
            .await
            .ok()?
            .ok()?;
            if !output.status.success() {
                return None;
            }
            String::from_utf8_lossy(&output.stdout)
                .lines()
                .find_map(|line| {
                    let (_, reading) = line.split_once('\t')?;
                    let (percent, tail) = reading.split_once("%;")?;
                    let percent = percent.trim().parse::<u8>().ok().filter(|p| *p <= 100)?;
                    let charging = match tail.split(';').next()?.trim() {
                        "charging" => Some(true),
                        "discharging" | "charged" | "not charging" | "AC attached" => Some(false),
                        _ => None,
                    };
                    Some(Battery { percent, charging })
                })
        }
        #[cfg(target_os = "linux")]
        {
            tokio::task::spawn_blocking(|| {
                let supplies = std::fs::read_dir("/sys/class/power_supply").ok()?;
                supplies.flatten().find_map(|supply| {
                    let path = supply.path();
                    if std::fs::read_to_string(path.join("type")).ok()?.trim() != "Battery"
                        || std::fs::read_to_string(path.join("scope"))
                            .is_ok_and(|scope| scope.trim() == "Device")
                    {
                        return None;
                    }
                    let percent = std::fs::read_to_string(path.join("capacity"))
                        .ok()?
                        .trim()
                        .parse::<u8>()
                        .ok()
                        .filter(|p| *p <= 100)?;
                    let charging =
                        std::fs::read_to_string(path.join("status"))
                            .ok()
                            .and_then(|status| match status.trim() {
                                "Charging" => Some(true),
                                "Discharging" | "Full" | "Not charging" => Some(false),
                                _ => None,
                            });
                    Some(Battery { percent, charging })
                })
            })
            .await
            .ok()
            .flatten()
        }
        #[cfg(not(any(
            target_os = "android",
            target_os = "windows",
            target_os = "macos",
            target_os = "linux"
        )))]
        None
    }
}
