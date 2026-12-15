use super::computer_peer;
use crate::config::{self, DeviceEntry, DeviceSettings, DeviceSummary};
use base64::{engine::general_purpose::STANDARD, Engine};
use russh::{
    client,
    keys::{self, ssh_key::Fingerprint, Algorithm, HashAlg, PublicKeyOrCertificate},
    ChannelMsg,
};
use serde::{Deserialize, Serialize};
use std::{
    borrow::Cow,
    net::{IpAddr, Ipv4Addr, UdpSocket},
    sync::Arc,
    time::Duration,
};
use tauri::AppHandle;
use tokio::time::timeout;
use uuid::Uuid;

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ComputerOs {
    Windows,
    Linux,
    Macos,
}

#[derive(Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum ComputerTransport {
    #[default]
    Ssh,
    Frog,
}

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct ComputerOptions {
    pub(crate) host: String,
    port: u16,
    os: ComputerOs,
    #[serde(default)]
    transport: ComputerTransport,
    #[serde(default)]
    username: String,
    #[serde(default)]
    fingerprint: String,
    mac: String,
    broadcast: Ipv4Addr,
}

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct ComputerConfig {
    #[serde(flatten)]
    pub(crate) options: ComputerOptions,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    private_key: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    peer_key: String,
}

impl ComputerConfig {
    fn set_credential(&mut self, credential: &str) {
        self.private_key.clear();
        self.peer_key.clear();
        match self.options.transport {
            ComputerTransport::Ssh => self.private_key = credential.into(),
            ComputerTransport::Frog => self.peer_key = credential.into(),
        }
    }

    pub(crate) fn validate(&self) -> Result<(), String> {
        let options = &self.options;
        let host = options.host.as_str();
        if host.parse::<IpAddr>().is_err()
            && (host.is_empty()
                || host.len() > 253
                || !host.trim_end_matches('.').split('.').all(|label| {
                    !label.is_empty()
                        && label.len() <= 63
                        && label
                            .bytes()
                            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
                }))
        {
            return Err("Enter a hostname or IP address".into());
        }
        if options.port == 0 {
            return Err("Enter a port from 1 to 65535".into());
        }
        if !options.mac.is_empty() {
            mac_bytes(&options.mac)?;
            if options.broadcast.is_unspecified() || options.broadcast.is_multicast() {
                return Err("Enter a valid IPv4 broadcast address".into());
            }
        }
        match options.transport {
            ComputerTransport::Ssh => {
                if options.username.is_empty() || options.username.chars().any(char::is_control) {
                    return Err("Enter an SSH username".into());
                }
                if !matches!(options.fingerprint.parse(), Ok(Fingerprint::Sha256(_))) {
                    return Err("Enter the server's SHA256 SSH host key fingerprint".into());
                }
                keys::decode_secret_key(&self.private_key, None)
                    .map_err(|_| "Enter a valid, unencrypted OpenSSH private key".to_string())?;
            }
            ComputerTransport::Frog => {
                computer_peer::pairing_key(&self.peer_key)?;
            }
        }
        Ok(())
    }
}

fn mac_bytes(mac: &str) -> Result<[u8; 6], String> {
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

fn wake(options: &ComputerOptions) -> Result<(), String> {
    if options.mac.is_empty() {
        return Err("Add a MAC address in Computer settings to enable Wake-on-LAN".into());
    }
    let packet = magic_packet(mac_bytes(&options.mac)?);
    let send = || -> std::io::Result<()> {
        let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))?;
        socket.set_broadcast(true)?;
        socket.send_to(&packet, (options.broadcast, 9))?;
        Ok(())
    };
    send().map_err(|error| format!("Could not send wake packet: {error}"))
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ComputerAction {
    Wake,
    Sleep,
    Shutdown,
    Restart,
}

fn powershell(script: &str) -> String {
    let utf16: Vec<_> = script.encode_utf16().flat_map(u16::to_le_bytes).collect();
    format!(
        "powershell.exe -NoProfile -NonInteractive -EncodedCommand {}",
        STANDARD.encode(utf16)
    )
}

pub(crate) fn power_command(os: ComputerOs, action: ComputerAction) -> Option<String> {
    use ComputerAction::*;
    use ComputerOs::*;
    Some(match (os, action) {
        (_, Wake) => return None,
        (Windows, Shutdown) => "shutdown.exe /s /t 0",
        (Windows, Restart) => "shutdown.exe /r /t 0",
        (Windows, Sleep) => return Some(powershell(
            "$ErrorActionPreference = 'Stop'; Add-Type -AssemblyName System.Windows.Forms; \
             if (-not [System.Windows.Forms.Application]::SetSuspendState('Suspend', $false, $false)) \
             { throw 'Windows rejected the sleep request. Check the SSH account power permissions and available sleep states.' }"
        )),
        (Linux, Shutdown) => "sudo -n /usr/bin/systemctl --no-ask-password poweroff",
        (Linux, Restart) => "sudo -n /usr/bin/systemctl --no-ask-password reboot",
        (Linux, Sleep) => "sudo -n /usr/bin/systemctl --no-ask-password suspend",
        (Macos, Shutdown) => "/usr/bin/sudo -n /sbin/shutdown -h now",
        (Macos, Restart) => "/usr/bin/sudo -n /sbin/shutdown -r now",
        (Macos, Sleep) => "/usr/bin/sudo -n /usr/bin/pmset sleepnow",
    }.into())
}

struct ComputerHostKey(Fingerprint);

impl client::Handler for ComputerHostKey {
    type Error = anyhow::Error;

    async fn check_server_key(
        &mut self,
        server_key: &PublicKeyOrCertificate,
    ) -> Result<bool, Self::Error> {
        let PublicKeyOrCertificate::PublicKey { key, .. } = server_key else {
            return Ok(false);
        };
        Ok(key.fingerprint(HashAlg::Sha256) == self.0)
    }
}

struct CommandOutput {
    stdout: String,
    confirmed: bool,
}

async fn connect(config: &ComputerConfig) -> Result<client::Handle<ComputerHostKey>, String> {
    let options = &config.options;
    let fingerprint: Fingerprint = options
        .fingerprint
        .parse()
        .map_err(|_| "Invalid SSH host key fingerprint".to_string())?;
    let key = keys::decode_secret_key(&config.private_key, None)
        .map_err(|_| "Invalid SSH private key".to_string())?;
    let mut ssh_config = client::Config::default();
    ssh_config.preferred.key = Cow::Borrowed(&[Algorithm::Ed25519]);
    let connection = client::connect(
        Arc::new(ssh_config),
        (options.host.as_str(), options.port),
        ComputerHostKey(fingerprint),
    );
    let mut session = timeout(Duration::from_secs(5), connection)
        .await
        .map_err(|_| {
            "SSH connection timed out. Check that the computer is awake and reachable.".to_string()
        })?
        .map_err(|error| match error.downcast_ref::<russh::Error>() {
            Some(russh::Error::UnknownKey) => {
                "SSH host key did not match the saved fingerprint".into()
            }
            _ => format!("SSH connection failed: {error}"),
        })?;
    let authenticated = timeout(Duration::from_secs(5), async {
        let hash = session.best_supported_rsa_hash().await?.flatten();
        session
            .authenticate_publickey(
                &options.username,
                keys::PrivateKeyWithHashAlg::new(Arc::new(key), hash),
            )
            .await
    })
    .await
    .map_err(|_| "SSH authentication timed out".to_string())?
    .map_err(|error| format!("SSH authentication failed: {error}"))?;
    if !authenticated.success() {
        return Err("SSH rejected the key for this account".into());
    }
    Ok(session)
}

async fn run_command(
    session: &mut client::Handle<ComputerHostKey>,
    command: String,
) -> Result<CommandOutput, String> {
    let mut channel = timeout(Duration::from_secs(5), session.channel_open_session())
        .await
        .map_err(|_| "Opening the SSH session timed out".to_string())?
        .map_err(|error| format!("Could not open SSH session: {error}"))?;
    channel
        .exec(true, command)
        .await
        .map_err(|error| format!("Could not send SSH command: {error}"))?;

    let mut stdout = Vec::new();
    let mut stderr = Vec::new();
    let exit = timeout(Duration::from_secs(12), async {
        while let Some(message) = channel.wait().await {
            match message {
                ChannelMsg::Data { data } if stdout.len() < 8192 => stdout.extend_from_slice(&data),
                ChannelMsg::ExtendedData { data, .. } if stderr.len() < 8192 => {
                    stderr.extend_from_slice(&data)
                }
                ChannelMsg::ExitStatus { exit_status } => return Ok(Some(exit_status)),
                ChannelMsg::Failure | ChannelMsg::ExitSignal { .. } => {
                    return Err("The SSH command was rejected or interrupted".to_string())
                }
                _ => {}
            }
        }
        Ok(None)
    })
    .await
    .unwrap_or(Ok(None))?;
    let stdout = String::from_utf8_lossy(&stdout).into_owned();
    if let Some(status) = exit.filter(|status| *status != 0) {
        let stderr = String::from_utf8_lossy(&stderr);
        let detail = if stderr.trim().is_empty() {
            stdout.trim()
        } else {
            stderr.trim()
        };
        return Err(if detail.is_empty() {
            format!("The command exited with status {status}")
        } else {
            detail.into()
        });
    }
    Ok(CommandOutput {
        stdout,
        confirmed: exit.is_some(),
    })
}

fn load(app: &AppHandle, device_id: &str) -> Result<ComputerConfig, String> {
    match &config::read(app)?.device(device_id)?.settings {
        DeviceSettings::Computer(computer) => Ok(computer.clone()),
        _ => Err("Device is not a computer".into()),
    }
}

#[tauri::command]
pub(crate) fn get_computer(app: AppHandle, device_id: String) -> Result<ComputerOptions, String> {
    Ok(load(&app, &device_id)?.options)
}

#[tauri::command]
pub(crate) fn save_computer(
    app: AppHandle,
    device_id: Option<String>,
    name: String,
    mut options: ComputerOptions,
    credential: String,
) -> Result<DeviceSummary, String> {
    options.host = options.host.trim().into();
    options.username = options.username.trim().into();
    options.fingerprint = options.fingerprint.trim().into();
    options.mac = options.mac.trim().into();
    let name = name.trim().to_owned();
    let credential = credential.trim();
    config::update(&app, |store| {
        if let Some(id) = device_id {
            let device = store.device_mut(&id)?;
            let DeviceSettings::Computer(computer) = &mut device.settings else {
                return Err("Device is not a computer".into());
            };
            let switched = computer.options.transport != options.transport;
            computer.options = options;
            if switched || !credential.is_empty() {
                computer.set_credential(credential);
            }
            device.name = name;
            return Ok(DeviceSummary::from(&*device));
        }
        let mut computer = ComputerConfig {
            options,
            private_key: String::new(),
            peer_key: String::new(),
        };
        computer.set_credential(credential);
        let device = DeviceEntry {
            id: Uuid::new_v4().to_string(),
            name,
            settings: DeviceSettings::Computer(computer),
        };
        let summary = DeviceSummary::from(&device);
        store.devices.push(device);
        Ok(summary)
    })
}

#[tauri::command]
pub(crate) async fn check_computer(app: AppHandle, device_id: String) -> Result<(), String> {
    let computer = load(&app, &device_id)?;
    if computer.options.transport == ComputerTransport::Frog {
        computer_peer::request(
            &computer.options.host,
            computer.options.port,
            &computer.peer_key,
            computer.options.os,
            None,
        )
        .await?;
        return Ok(());
    }
    let mut session = connect(&computer).await?;
    let (command, expected) = match computer.options.os {
        ComputerOs::Windows => (
            powershell("[System.Environment]::OSVersion.Platform"),
            "Win32NT",
        ),
        ComputerOs::Linux => ("uname -s".into(), "Linux"),
        ComputerOs::Macos => ("uname -s".into(), "Darwin"),
    };
    let output = run_command(&mut session, command).await?;
    if !output.confirmed {
        return Err("SSH connected, but the OS check did not finish".into());
    }
    if output.stdout.trim() != expected {
        return Err("The SSH host did not report the operating system selected in settings".into());
    }
    Ok(())
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum PowerResult {
    WakeSent,
    Accepted,
    Unconfirmed,
}

#[tauri::command]
pub(crate) async fn computer_power(
    app: AppHandle,
    device_id: String,
    action: ComputerAction,
) -> Result<PowerResult, String> {
    let computer = load(&app, &device_id)?;
    let Some(command) = power_command(computer.options.os, action) else {
        wake(&computer.options)?;
        return Ok(PowerResult::WakeSent);
    };
    if computer.options.transport == ComputerTransport::Frog {
        return computer_peer::request(
            &computer.options.host,
            computer.options.port,
            &computer.peer_key,
            computer.options.os,
            Some(action),
        )
        .await;
    }
    let mut session = connect(&computer).await?;
    let output = run_command(&mut session, command).await?;
    Ok(if output.confirmed {
        PowerResult::Accepted
    } else {
        PowerResult::Unconfirmed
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
