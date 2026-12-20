use super::{AppConfig, DeviceSettings};
use crate::devices::frog::FrogConfig;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use uuid::Uuid;

pub(crate) const LIMIT: usize = 2 * 1024 * 1024;

#[derive(Default, Deserialize, Serialize)]
struct State {
    enabled: bool,
    // Keep the transport connections independently of the replicated file. A
    // valid snapshot need not list the Frog that originally sent it.
    peers: BTreeMap<Uuid, FrogConfig>,
    #[serde(default)]
    includes_lan_peers: bool,
}

#[derive(Serialize)]
pub(crate) struct Status {
    enabled: bool,
    revision: Option<i64>,
    peer_count: usize,
    connected: bool,
}

static CONTACT: OnceLock<Mutex<BTreeMap<Uuid, Instant>>> = OnceLock::new();

fn state_path(path: &Path) -> PathBuf {
    path.with_file_name("frog-full-sync.json")
}

fn read_state(path: &Path) -> Result<State, String> {
    match fs::read(state_path(path)) {
        Ok(bytes) => {
            serde_json::from_slice(&bytes).map_err(|_| "Invalid full config sync settings".into())
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(State::default()),
        Err(error) => Err(error.to_string()),
    }
}

pub(super) fn next_revision(path: &Path, revision: i64) -> Result<i64, String> {
    let next = revision.saturating_add(1);
    if read_state(path)?.enabled {
        Ok(next.max(milliseconds(SystemTime::now())))
    } else {
        Ok(next)
    }
}

fn milliseconds(time: SystemTime) -> i64 {
    time.duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|duration| i64::try_from(duration.as_millis()).ok())
        .unwrap_or(1)
}

fn write_private(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let dir = path.parent().ok_or("Missing Frog data directory")?;
    let mut file = tempfile::NamedTempFile::new_in(dir).map_err(|error| error.to_string())?;
    file.write_all(bytes).map_err(|error| error.to_string())?;
    file.as_file()
        .sync_all()
        .map_err(|error| error.to_string())?;
    file.persist(path).map_err(|error| error.to_string())?;
    Ok(())
}

fn transport_peers(config: &AppConfig, local: Uuid) -> BTreeMap<Uuid, FrogConfig> {
    config
        .devices
        .iter()
        .filter_map(|entry| {
            let DeviceSettings::Frog(peer) = &entry.settings else {
                return None;
            };
            let id = peer.peer_id?;
            (id != local && !peer.token.is_empty()).then(|| (id, peer.clone()))
        })
        .collect()
}

pub(crate) fn configure(path: &Path, local: Uuid, enabled: bool) -> Result<(), String> {
    let _guard = super::lock(path)?;
    let mut state = read_state(path)?;
    if enabled {
        let config = super::read_file_unlocked(path)?.ok_or("Frog config is unavailable")?;
        state.peers.extend(transport_peers(&config, local));
        if state.peers.is_empty() {
            return Err(
                "Add a saved Frog with an API token before turning on full config sync.".into(),
            );
        }
        state.includes_lan_peers = true;
        let modified = fs::metadata(path)
            .and_then(|file| file.modified())
            .map_err(|error| error.to_string())?;
        let source = fs::read_to_string(path).map_err(|error| error.to_string())?;
        let revision = super::revision_from_source(&source);
        if revision < 1_000_000_000_000 {
            let mut document: toml::Table =
                toml::from_str(&source).map_err(|_| "Invalid Frog config")?;
            document.insert(
                super::REVISION_KEY.into(),
                toml::Value::Integer(milliseconds(modified).max(revision)),
            );
            let stamped = toml::to_string_pretty(&document).map_err(|error| error.to_string())?;
            write_private(path, stamped.as_bytes())?;
        }
    }
    state.enabled = enabled;
    write_private(
        &state_path(path),
        &serde_json::to_vec(&state).map_err(|error| error.to_string())?,
    )
}

fn migrate_lan_peers(path: &Path, local: Uuid, mut state: State) -> Result<State, String> {
    if state.enabled && !state.includes_lan_peers {
        let config = super::read_file_unlocked(path)?.ok_or("Frog config is unavailable")?;
        state.peers.extend(transport_peers(&config, local));
        state.includes_lan_peers = true;
        write_private(
            &state_path(path),
            &serde_json::to_vec(&state).map_err(|error| error.to_string())?,
        )?;
    }
    Ok(state)
}

pub(crate) fn targets(path: &Path, local: Uuid) -> Result<Vec<FrogConfig>, String> {
    let _guard = super::lock(path)?;
    let mut state = migrate_lan_peers(path, local, read_state(path)?)?;
    if !state.enabled {
        return Ok(Vec::new());
    }
    let config = super::read_file_unlocked(path)?.ok_or("Frog config is unavailable")?;
    let mut changed = false;
    for (id, peer) in transport_peers(&config, local) {
        if let Some(saved) = state.peers.get_mut(&id) {
            if *saved != peer {
                *saved = peer;
                changed = true;
            }
        }
    }
    if changed {
        write_private(
            &state_path(path),
            &serde_json::to_vec(&state).map_err(|error| error.to_string())?,
        )?;
    }
    Ok(state.peers.into_values().collect())
}

pub(crate) fn report(id: Uuid) {
    if let Ok(mut contact) = CONTACT.get_or_init(Mutex::default).lock() {
        contact.insert(id, Instant::now());
    }
}

pub(crate) fn exchange(
    path: &Path,
    peer: Uuid,
    relay_peer: Option<&str>,
    received: Option<&[u8]>,
) -> Result<(Vec<u8>, bool), String> {
    let _guard = super::lock(path)?;
    let state = read_state(path)?;
    if !state.enabled
        || !state.peers.get(&peer).is_some_and(|entry| {
            relay_peer.is_none_or(|id| entry.relay_peer_id.as_deref() == Some(id))
        })
    {
        return Err("This Frog is not an enabled full config sync peer".into());
    }
    let local = fs::read_to_string(path).map_err(|error| error.to_string())?;
    if local.len() > LIMIT {
        return Err("Frog config exceeds the sync size limit".into());
    }
    if let Some(received) = received {
        if received.len() > LIMIT {
            return Err("Frog config exceeds the sync size limit".into());
        }
        let remote = std::str::from_utf8(received).map_err(|_| "Invalid Frog config encoding")?;
        super::parse(remote)?;
        let remote_revision = super::revision_from_source(remote);
        if (remote_revision, remote) > (super::revision_from_source(&local), local.as_str()) {
            write_private(
                &path.with_file_name("frog.before-full-sync.toml"),
                local.as_bytes(),
            )?;
            write_private(path, remote.as_bytes())?;
            return Ok((received.to_vec(), true));
        }
    }
    Ok((local.into_bytes(), false))
}

#[tauri::command]
pub(crate) fn config_sync_status(app: tauri::AppHandle) -> Result<Status, String> {
    let path = super::path(&app)?;
    let _guard = super::lock(&path)?;
    let state = read_state(&path)?;
    let connected = state.enabled
        && CONTACT
            .get()
            .and_then(|contact| contact.lock().ok())
            .is_some_and(|contact| {
                state.peers.keys().any(|id| {
                    contact
                        .get(id)
                        .is_some_and(|seen| seen.elapsed() < Duration::from_secs(30))
                })
            });
    Ok(Status {
        enabled: state.enabled,
        revision: state
            .enabled
            .then(|| super::config_revision(&path))
            .transpose()?,
        peer_count: state.peers.len(),
        connected,
    })
}

#[tauri::command]
pub(crate) fn configure_config_sync(app: tauri::AppHandle, enabled: bool) -> Result<(), String> {
    let path = super::path(&app)?;
    let (local, _) = crate::frog_api::server::local_identity(&path)?;
    configure(&path, local, enabled)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(revision: i64, entry: Uuid, target: Uuid, relay_id: &str, name: &str) -> String {
        format!(
            r#"_frog_config_revision = {revision}
version = 1
device_executor_mode = "relay_only"
# This comment must survive transport.

[[devices]]
id = "{entry}"
name = "{name}"
[devices.settings]
type = "frog"
host = "127.0.0.1"
port = 47921
peer_id = "{target}"
relay_peer_id = "{relay_id}"
token = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"
mac = ""
broadcast = "255.255.255.255"
"#
        )
    }

    #[test]
    fn full_snapshot_replaces_the_exact_file_and_keeps_the_original_connection() {
        let dir = tempfile::tempdir().unwrap();
        let mac = dir.path().join("mac.toml");
        let phone = dir.path().join("phone.toml");
        // Connection identities are independent of the application UUIDs.
        let mac_relay = libp2p::identity::Keypair::generate_ed25519()
            .public()
            .to_peer_id()
            .to_string();
        let phone_relay = libp2p::identity::Keypair::generate_ed25519()
            .public()
            .to_peer_id()
            .to_string();
        let [mac_id, phone_id, entry] = std::array::from_fn(|_| Uuid::new_v4());
        let old = fixture(1_700_000_000_001, entry, mac_id, &mac_relay, "Mac");
        let new = fixture(1_700_000_000_005, entry, phone_id, &phone_relay, "Phone");
        // State is scoped to a data directory in the app.
        let phone_dir = tempfile::tempdir().unwrap();
        let phone = phone_dir.path().join(phone.file_name().unwrap());
        fs::write(&mac, &new).unwrap();
        fs::write(&phone, &old).unwrap();
        configure(&mac, mac_id, true).unwrap();
        configure(&phone, phone_id, true).unwrap();

        let (outgoing, _) = exchange(&mac, phone_id, Some(&phone_relay), None).unwrap();
        assert!(exchange(&phone, mac_id, Some(&phone_relay), Some(&outgoing)).is_err());
        assert_eq!(fs::read_to_string(&phone).unwrap(), old);
        let (reply, changed) = exchange(&phone, mac_id, Some(&mac_relay), Some(&outgoing)).unwrap();
        assert!(changed);
        assert_eq!(fs::read(&mac).unwrap(), fs::read(&phone).unwrap());
        assert_eq!(
            fs::read_to_string(phone.with_file_name("frog.before-full-sync.toml")).unwrap(),
            old
        );
        assert_eq!(reply, new.as_bytes());
        assert!(
            !exchange(&phone, mac_id, Some(&mac_relay), Some(old.as_bytes()))
                .unwrap()
                .1
        );
        assert_eq!(targets(&phone, phone_id).unwrap()[0].peer_id, Some(mac_id));

        super::super::update_file(&mac, |config| {
            let DeviceSettings::Frog(peer) = &mut config.devices[0].settings else {
                panic!("expected a Frog peer");
            };
            peer.host = "192.168.1.178".into();
            Ok(())
        })
        .unwrap();
        assert_eq!(targets(&mac, mac_id).unwrap()[0].host, "192.168.1.178");
        let (updated, _) = exchange(&mac, phone_id, None, None).unwrap();
        exchange(&phone, mac_id, None, Some(&updated)).unwrap();

        super::super::update_file(&phone, |config| {
            config.devices[0].name = "New phone name".into();
            Ok(())
        })
        .unwrap();
        let (outgoing, _) = exchange(&phone, mac_id, Some(&mac_relay), None).unwrap();
        assert!(
            exchange(&mac, phone_id, Some(&phone_relay), Some(&outgoing))
                .unwrap()
                .1
        );
        assert_eq!(fs::read(&mac).unwrap(), fs::read(&phone).unwrap());
        assert_eq!(
            super::super::config_revision(&mac).unwrap(),
            super::super::config_revision(&phone).unwrap()
        );
    }
}
