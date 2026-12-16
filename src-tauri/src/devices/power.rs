use base64::{engine::general_purpose::STANDARD, Engine};
use serde::{Deserialize, Serialize};
use std::{
    net::{Ipv4Addr, UdpSocket},
    time::Duration,
};
use tokio::time::timeout;

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ComputerOs {
    Windows,
    Linux,
    Macos,
}

impl ComputerOs {
    pub(crate) fn from_platform(os: &str) -> Option<Self> {
        match os {
            "windows" => Some(Self::Windows),
            "macos" => Some(Self::Macos),
            "linux" => Some(Self::Linux),
            _ => None,
        }
    }
}

pub(crate) fn mac_bytes(mac: &str) -> Result<[u8; 6], String> {
    let parts: Vec<_> = mac.split([':', '-']).collect();
    if parts.len() != 6 || parts.iter().any(|part| part.len() != 2) {
        return Err("Enter a MAC address with six hex bytes".into());
    }
    let mut bytes = [0; 6];
    for (byte, part) in bytes.iter_mut().zip(parts) {
        *byte = u8::from_str_radix(part, 16)
            .map_err(|_| "Enter a MAC address with six hex bytes".to_string())?;
    }
    if bytes == [0; 6] || bytes[0] & 1 != 0 {
        return Err("Enter the computer's unicast Ethernet MAC address".into());
    }
    Ok(bytes)
}

fn magic_packet(mac: [u8; 6]) -> [u8; 102] {
    let mut packet = [0xff; 102];
    for chunk in packet[6..].chunks_exact_mut(6) {
        chunk.copy_from_slice(&mac);
    }
    packet
}

pub(crate) fn wake(mac: &str, broadcast: Ipv4Addr) -> Result<(), String> {
    if mac.is_empty() {
        return Err("Add a MAC address in Frog settings to enable Wake-on-LAN".into());
    }
    let packet = magic_packet(mac_bytes(mac)?);
    let send = || -> std::io::Result<()> {
        let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))?;
        socket.set_broadcast(true)?;
        socket.send_to(&packet, (broadcast, 9))?;
        Ok(())
    };
    send().map_err(|error| format!("Could not send wake packet: {error}"))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum PowerAction {
    Wake,
    Sleep,
    Shutdown,
    Restart,
}

impl PowerAction {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Wake => "wake",
            Self::Sleep => "sleep",
            Self::Shutdown => "shutdown",
            Self::Restart => "restart",
        }
    }
}

fn powershell(script: &str) -> String {
    let utf16: Vec<_> = script.encode_utf16().flat_map(u16::to_le_bytes).collect();
    format!(
        "powershell.exe -NoProfile -NonInteractive -EncodedCommand {}",
        STANDARD.encode(utf16)
    )
}

fn power_command(os: ComputerOs, action: PowerAction) -> Option<String> {
    use ComputerOs::*;
    use PowerAction::*;
    Some(match (os, action) {
        (_, Wake) => return None,
        (Windows, Shutdown) => "shutdown.exe /s /t 0",
        (Windows, Restart) => "shutdown.exe /r /t 0",
        (Windows, Sleep) => return Some(powershell(
            "$ErrorActionPreference = 'Stop'; Add-Type -AssemblyName System.Windows.Forms; \
             if (-not [System.Windows.Forms.Application]::SetSuspendState('Suspend', $false, $false)) \
             { throw 'Windows rejected the sleep request. Check the account power permissions and available sleep states.' }"
        )),
        (Linux, Shutdown) => "sudo -n /usr/bin/systemctl --no-ask-password poweroff",
        (Linux, Restart) => "sudo -n /usr/bin/systemctl --no-ask-password reboot",
        (Linux, Sleep) => "sudo -n /usr/bin/systemctl --no-ask-password suspend",
        (Macos, Shutdown) => "/usr/bin/sudo -n /sbin/shutdown -h now",
        (Macos, Restart) => "/usr/bin/sudo -n /sbin/shutdown -r now",
        (Macos, Sleep) => "/usr/bin/sudo -n /usr/bin/pmset sleepnow",
    }.into())
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum PowerResult {
    WakeSent,
    Accepted,
    Unconfirmed,
}

pub(crate) fn local_os() -> Option<ComputerOs> {
    ComputerOs::from_platform(std::env::consts::OS)
}

pub(crate) async fn local_power(
    os: ComputerOs,
    action: PowerAction,
) -> Result<PowerResult, String> {
    // All words are fixed executable names, literal arguments, or encoded PowerShell.
    let command = power_command(os, action).ok_or("Wake requires a separate LAN sender")?;
    let mut words = command.split_ascii_whitespace();
    let mut process = tokio::process::Command::new(words.next().ok_or("Missing power command")?);
    #[cfg(target_os = "windows")]
    process.creation_flags(0x08000000); // CREATE_NO_WINDOW
    process.args(words).kill_on_drop(true);
    let output = match timeout(Duration::from_secs(12), process.output()).await {
        Ok(output) => output.map_err(|error| format!("Could not run power command: {error}"))?,
        Err(_) => return Ok(PowerResult::Unconfirmed),
    };
    if output.status.success() {
        return Ok(PowerResult::Accepted);
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    let detail = stderr.trim();
    Err(if detail.is_empty() {
        format!("Power command failed ({})", output.status)
    } else {
        detail.chars().take(400).collect()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wake_packet_contains_only_the_target_mac_after_the_header() {
        let mac = mac_bytes("9C-6B-00-60-48-36").unwrap();
        let packet = magic_packet(mac);
        assert_eq!(&packet[..6], &[0xff; 6]);
        assert!(packet[6..].chunks_exact(6).all(|chunk| chunk == mac));
        assert!(mac_bytes("ff:ff:ff:ff:ff:ff").is_err());
    }
}
