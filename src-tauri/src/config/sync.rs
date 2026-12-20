use super::{AppConfig, DeviceEntry, DeviceSettings};
use automerge::{
    transaction::Transactable, AutoCommit, ChangeHash, ReadDoc, ScalarValue, Value, ROOT,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::Write,
    path::{Path, PathBuf},
};
use std::{
    sync::{Mutex, OnceLock},
    time::{Duration, Instant},
};
use uuid::Uuid;

type Fields = BTreeMap<String, String>;
type Devices = BTreeMap<String, Fields>;

const REVISION_KEY: &str = "frog_edit";
const PROJECTION_VERSION: u8 = 1;
pub(crate) const LIMIT: usize = 2 * 1024 * 1024 - 16;

#[derive(Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Mode {
    #[default]
    Local,
    #[serde(alias = "joining")]
    Active,
    Paused,
}

impl Mode {
    fn enabled(&self) -> bool {
        matches!(self, Self::Active)
    }
}

#[derive(Default, Serialize, Deserialize)]
struct Store {
    mode: Mode,
    #[serde(with = "binary")]
    document: Vec<u8>,
    baseline: Devices,
    #[serde(default)]
    pending_projection: bool,
    #[serde(default)]
    projection_version: u8,
}

mod binary {
    use base64::{engine::general_purpose::STANDARD, Engine};
    use serde::{Deserialize, Deserializer, Serializer};

    pub(super) fn serialize<S: Serializer>(bytes: &[u8], serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&STANDARD.encode(bytes))
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Vec<u8>, D::Error> {
        STANDARD
            .decode(String::deserialize(deserializer)?)
            .map_err(serde::de::Error::custom)
    }
}

static CONTACT: OnceLock<Mutex<BTreeMap<Uuid, Instant>>> = OnceLock::new();

pub(crate) fn report(peer: Uuid, success: bool) {
    if success {
        if let Ok(mut contact) = CONTACT.get_or_init(Mutex::default).lock() {
            contact.insert(peer, Instant::now());
        }
    }
}

#[derive(Serialize)]
pub(crate) struct Status {
    enabled: bool,
    revision: Option<u64>,
    local_revision: i64,
    peer_count: usize,
    connected: bool,
    conflicts: Vec<Conflict>,
}

#[derive(Serialize)]
struct Conflict {
    key: String,
    label: String,
    choices: Vec<String>,
}

#[derive(Serialize, Deserialize)]
struct Revision {
    heads: Vec<String>,
}

#[derive(Serialize, Deserialize)]
struct Proposal {
    value: Option<String>,
    prior: Option<String>,
}

fn path(config: &Path) -> PathBuf {
    config.with_file_name("frog-sync.json")
}

fn read_store(config: &Path) -> Result<Option<Store>, String> {
    match fs::read(path(config)) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(|_| "Invalid Frog sync storage".into()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.to_string()),
    }
}

fn save_store(config: &Path, store: &Store) -> Result<(), String> {
    let path = path(config);
    let mut file =
        tempfile::NamedTempFile::new_in(path.parent().ok_or("Missing Frog data directory")?)
            .map_err(error)?;
    serde_json::to_writer(&mut file, store).map_err(error)?;
    file.flush().map_err(error)?;
    file.as_file().sync_all().map_err(error)?;
    file.persist(path).map_err(error)?;
    Ok(())
}

fn error(error: impl ToString) -> String {
    error.to_string()
}

fn groups(kind: &str) -> &'static [(&'static str, &'static [&'static str])] {
    match kind {
        "tv" => &[
            ("connection", &["tv_ip", "tv_mac", "broadcast_ip"]),
            (
                "preferred_bluetooth_address",
                &["preferred_bluetooth_address"],
            ),
        ],
        "bedside_lamp" | "color_bulb" => &[("connection", &["ip", "device_id"])],
        "polaris_kettle" => &[
            ("connection", &["ip", "mac", "model_id"]),
            ("quick_temperatures", &["quick_temperatures"]),
        ],
        "bosch_dishwasher" => &[("ip", &["ip"]), ("quickPrograms", &["quickPrograms"])],
        "gate" => &[("connection", &["phone", "gate_id", "property"])],
        "pixel" => &[("connection", &["address", "port"])],
        _ => &[],
    }
}

fn device_fields(device: &DeviceEntry) -> Result<Fields, String> {
    let kind = device.settings.kind();
    let settings = serde_json::to_value(&device.settings).map_err(error)?;
    let mut fields = Fields::from([
        (
            "name".into(),
            serde_json::to_string(&device.name).map_err(error)?,
        ),
        ("type".into(), serde_json::to_string(kind).map_err(error)?),
    ]);
    for (group, keys) in groups(kind) {
        let values: serde_json::Map<_, _> = keys
            .iter()
            .filter_map(|key| {
                settings
                    .get(key)
                    .map(|value| (key.to_string(), value.clone()))
            })
            .collect();
        fields.insert(
            (*group).into(),
            serde_json::to_string(&values).map_err(error)?,
        );
    }
    Ok(fields)
}

fn snapshot(config: &AppConfig) -> Result<Devices, String> {
    config
        .devices
        .iter()
        .filter(|device| !matches!(device.settings, DeviceSettings::Frog(_)))
        .map(|device| Ok((device.id.clone(), device_fields(device)?)))
        .collect()
}

fn write_delta(doc: &mut AutoCommit, before: &Devices, after: &Devices) -> Result<(), String> {
    for id in before.keys().filter(|id| !after.contains_key(*id)) {
        doc.put(ROOT, format!("{id}/removed"), true)
            .map_err(error)?;
    }
    for (id, fields) in after {
        if removed(doc, id)? {
            continue;
        }
        for (field, value) in fields {
            let prior = before.get(id).and_then(|fields| fields.get(field));
            if prior != Some(value) {
                write_field(
                    doc,
                    &format!("{id}/{field}"),
                    Some(value.clone()),
                    prior.cloned(),
                )?;
            }
        }
    }
    Ok(())
}

fn write_field(
    doc: &mut AutoCommit,
    key: &str,
    value: Option<String>,
    prior: Option<String>,
) -> Result<(), String> {
    let proposal = serde_json::to_string(&Proposal { value, prior }).map_err(error)?;
    doc.put(ROOT, key, proposal).map_err(error)?;
    Ok(())
}

fn removed(doc: &AutoCommit, id: &str) -> Result<bool, String> {
    Ok(doc.get_all(ROOT, format!("{id}/removed")).map_err(error)?.iter()
        .any(|(value, _)| matches!(value, Value::Scalar(value) if **value == ScalarValue::Boolean(true))))
}

fn proposals(doc: &AutoCommit, key: &str) -> Result<Vec<Proposal>, String> {
    let values = doc.get_all(ROOT, key).map_err(error)?;
    let mut proposals = values
        .into_iter()
        .map(|(value, operation)| {
            let text = value.as_str().ok_or("Invalid Frog sync field")?;
            let proposal: Proposal =
                serde_json::from_str(text).map_err(|_| "Invalid Frog sync field")?;
            Ok::<_, String>((proposal, operation))
        })
        .collect::<Result<Vec<_>, _>>()?;
    if proposals
        .windows(2)
        .any(|pair| pair[0].0.value != pair[1].0.value)
    {
        let mut snapshot = doc.clone();
        let document = snapshot.document();
        let mut pending: Vec<_> = proposals
            .iter()
            .filter_map(|(_, operation)| document.hash_for_opid(operation))
            .filter_map(|hash| document.get_change_meta_by_hash(&hash))
            .flat_map(|change| change.deps)
            .collect();
        let mut visited = BTreeSet::new();
        let mut initial_values = BTreeSet::new();
        while let Some(hash) = pending.pop() {
            if !visited.insert(hash) {
                continue;
            }
            if let Some(change) = document.get_change_meta_by_hash(&hash) {
                if change.deps.is_empty() {
                    for (value, _) in document.get_all_at(ROOT, key, &[hash]).map_err(error)? {
                        if let Some(value) = value.as_str() {
                            let initial: Proposal = serde_json::from_str(value).map_err(error)?;
                            initial_values.insert(initial.value);
                        }
                    }
                } else {
                    pending.extend(change.deps);
                }
            }
        }
        // Independent first snapshots can leave identical seed values behind after a rename.
        proposals.retain(|(proposal, operation)| {
            let initial = document
                .hash_for_opid(operation)
                .and_then(|hash| document.get_change_meta_by_hash(&hash))
                .is_some_and(|change| change.deps.is_empty());
            !initial || !initial_values.contains(&proposal.value)
        });
    }
    Ok(proposals
        .into_iter()
        .map(|(proposal, _)| proposal)
        .collect())
}

fn field_value(proposals: &[Proposal]) -> (Option<String>, bool) {
    let Some(first) = proposals.first() else {
        return (None, false);
    };
    if proposals.iter().all(|other| other.value == first.value) {
        return (first.value.clone(), false);
    }
    let common_prior = proposals.iter().all(|other| other.prior == first.prior);
    (common_prior.then(|| first.prior.clone()).flatten(), true)
}

fn resolved_field(doc: &AutoCommit, key: &str) -> Result<Option<String>, String> {
    let (value, conflicted) = field_value(&proposals(doc, key)?);
    if !conflicted || value.is_some() {
        return Ok(value);
    }
    // A peer may have edited the same field repeatedly before reconnecting.
    // Find the newest shared history of the conflicting assignments.
    let mut snapshot = doc.clone();
    let document = snapshot.document();
    let mut common: Option<BTreeSet<ChangeHash>> = None;
    for (_, operation) in document.get_all(ROOT, key).map_err(error)? {
        let Some(change) = document.hash_for_opid(&operation) else {
            return Ok(None);
        };
        let Some(change) = document.get_change_meta_by_hash(&change) else {
            return Ok(None);
        };
        let mut pending = change.deps;
        let mut ancestors = BTreeSet::new();
        while let Some(hash) = pending.pop() {
            if ancestors.insert(hash) {
                if let Some(change) = document.get_change_meta_by_hash(&hash) {
                    pending.extend(change.deps);
                }
            }
        }
        common = Some(match common {
            None => ancestors,
            Some(common) => common.intersection(&ancestors).copied().collect(),
        });
    }
    let Some(mut heads) = common else {
        return Ok(None);
    };
    for hash in heads.clone() {
        if let Some(change) = document.get_change_meta_by_hash(&hash) {
            for parent in change.deps {
                heads.remove(&parent);
            }
        }
    }
    let heads: Vec<_> = heads.into_iter().collect();
    let previous = document.get_all_at(ROOT, key, &heads).map_err(error)?;
    let proposals = previous
        .into_iter()
        .map(|(value, _)| {
            serde_json::from_str::<Proposal>(value.as_str().ok_or("Invalid Frog sync field")?)
                .map_err(|_| "Invalid Frog sync field".to_owned())
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(field_value(&proposals).0)
}

fn doc_ids(doc: &AutoCommit) -> BTreeSet<String> {
    doc.keys(ROOT)
        .filter_map(|key| {
            let (id, _) = key.split_once('/')?;
            Uuid::parse_str(id).ok()?;
            Some(id.into())
        })
        .collect()
}

fn shared_revision(doc: &AutoCommit) -> Result<u64, String> {
    let mut devices = Devices::new();
    for id in doc_ids(doc) {
        if removed(doc, &id)? {
            continue;
        }
        let Some(kind) = resolved_field(doc, &format!("{id}/type"))? else {
            continue;
        };
        let kind: String = serde_json::from_str(&kind).map_err(error)?;
        let mut fields = Fields::from([("type".into(), kind.clone())]);
        for field in std::iter::once("name").chain(groups(&kind).iter().map(|(field, _)| *field)) {
            if let Some(value) = resolved_field(doc, &format!("{id}/{field}"))? {
                fields.insert(field.to_string(), value);
            }
        }
        devices.insert(id, fields);
    }
    let digest = Sha256::digest(serde_json::to_vec(&devices).map_err(error)?);
    Ok(u64::from_be_bytes([
        0, 0, digest[0], digest[1], digest[2], digest[3], digest[4], digest[5],
    ]))
}

fn new_doc(config: &AppConfig) -> Result<(Store, AutoCommit), String> {
    let baseline = snapshot(config)?;
    let mut doc = AutoCommit::new();
    let local_actor = doc.get_actor().clone();
    // Frogs restored from the same backup should share one initial change.
    let seed = Sha256::digest(serde_json::to_vec(&baseline).map_err(error)?);
    doc.set_actor(automerge::ActorId::from(seed.as_slice()));
    doc.put(ROOT, "format", 1).map_err(error)?;
    write_delta(&mut doc, &Devices::new(), &baseline)?;
    doc.commit();
    doc.set_actor(local_actor);
    Ok((
        Store {
            baseline,
            ..Store::default()
        },
        doc,
    ))
}

fn load_doc(store: &Store) -> Result<AutoCommit, String> {
    AutoCommit::load(&store.document).map_err(|_| "Could not load Frog sync history".into())
}

fn apply_fields(config: &mut AppConfig, id: &str, doc: &AutoCommit) -> Result<(), String> {
    let index = config.devices.iter().position(|device| device.id == id);
    let value = |name: &str| resolved_field(doc, &format!("{id}/{name}"));
    let kind = value("type")?
        .map(|value| serde_json::from_str::<String>(&value))
        .transpose()
        .map_err(error)?;
    let Some(kind) = kind else { return Ok(()) };
    if groups(&kind).is_empty() {
        return Ok(());
    }
    let existing = index.map(|index| &config.devices[index]);
    if existing.is_some_and(|entry| entry.settings.kind() != kind) {
        return Ok(());
    }
    let mut settings = match existing {
        Some(entry) => serde_json::to_value(&entry.settings).map_err(error)?,
        None => serde_json::json!({ "type": kind }),
    };
    let name = value("name")?
        .map(|name| serde_json::from_str::<String>(&name))
        .transpose()
        .map_err(error)?
        .or_else(|| existing.map(|entry| entry.name.clone()));
    let Some(name) = name else { return Ok(()) };
    for (field, keys) in groups(&kind) {
        if let Some(value) = value(field)? {
            let values: serde_json::Map<String, serde_json::Value> =
                serde_json::from_str(&value).map_err(error)?;
            for key in *keys {
                if let Some(value) = values.get(*key) {
                    settings[*key] = value.clone();
                } else if let Some(settings) = settings.as_object_mut() {
                    settings.remove(*key);
                }
            }
        }
    }
    let Ok(settings) = serde_json::from_value::<DeviceSettings>(settings) else {
        return Ok(());
    };
    let entry = DeviceEntry {
        id: id.into(),
        name,
        settings,
    };
    let mut candidate = config.clone();
    if let Some(index) = index {
        candidate.devices[index] = entry;
    } else {
        candidate.devices.push(entry);
    }
    if super::validate(&candidate).is_ok() {
        *config = candidate;
    }
    Ok(())
}

fn project(config: &mut AppConfig, doc: &AutoCommit) -> Result<(), String> {
    for id in doc_ids(doc) {
        if removed(doc, &id)? {
            config.devices.retain(|device| {
                device.id != id || matches!(device.settings, DeviceSettings::Frog(_))
            });
        } else {
            apply_fields(config, &id, doc)?;
        }
    }
    Ok(())
}

fn capture(config: &AppConfig, store: &mut Store, doc: &mut AutoCommit) -> Result<(), String> {
    if doc.get_heads().is_empty() {
        let (initial, history) = new_doc(config)?;
        *doc = history;
        store.baseline = initial.baseline;
        return Ok(());
    }
    let current = snapshot(config)?;
    write_delta(doc, &store.baseline, &current)?;
    store.baseline = current;
    Ok(())
}

fn commit(
    path: &Path,
    store: &mut Store,
    doc: &mut AutoCommit,
    config: &mut AppConfig,
) -> Result<bool, String> {
    let previous = super::serialize(config)?;
    project(config, doc)?;
    let changed = super::serialize(config)? != previous;
    store.document = doc.save();
    if store.document.len() > LIMIT {
        return Err("Frog sync history exceeds the supported size".into());
    }
    store.baseline = snapshot(config)?;
    store.projection_version = PROJECTION_VERSION;
    store.pending_projection = changed;
    save_store(path, store)?;
    if changed {
        super::write_file(path, config)?;
        store.pending_projection = false;
        save_store(path, store)?;
    }
    Ok(changed)
}

fn recover(path: &Path, store: &mut Store, config: &mut AppConfig) -> Result<bool, String> {
    if !store.pending_projection {
        return Ok(false);
    }
    project(config, &load_doc(store)?)?;
    super::write_file(path, config)?;
    store.baseline = snapshot(config)?;
    store.pending_projection = false;
    save_store(path, store)?;
    Ok(true)
}

pub(super) fn recover_projection(path: &Path, config: &mut AppConfig) -> Result<(), String> {
    if let Some(mut store) = read_store(path)? {
        recover(path, &mut store, config)?;
    }
    Ok(())
}

fn peers(config: &AppConfig) -> impl Iterator<Item = (&crate::devices::frog::FrogConfig, Uuid)> {
    config.devices.iter().filter_map(|entry| {
        let DeviceSettings::Frog(peer) = &entry.settings else {
            return None;
        };
        Some((peer, peer.peer_id?))
    })
}

pub(crate) fn targets(
    path: &Path,
    local: Uuid,
) -> Result<Vec<crate::devices::frog::FrogConfig>, String> {
    let _guard = super::lock(path)?;
    let Some(store) = read_store(path)? else {
        return Ok(Vec::new());
    };
    if !store.mode.enabled() {
        return Ok(Vec::new());
    }
    let config = super::read_file_unlocked(path)?.unwrap_or_default();
    Ok(peers(&config)
        .filter(|(_, id)| *id != local)
        .map(|(peer, _)| peer.clone())
        .collect())
}

fn conflicts(config: &AppConfig, doc: &AutoCommit) -> Result<Vec<Conflict>, String> {
    let mut conflicts = Vec::new();
    for key in doc.keys(ROOT) {
        let Some((id, field)) = key.split_once('/') else {
            continue;
        };
        if Uuid::parse_str(id).is_err() || matches!(field, "removed" | "type") || removed(doc, id)?
        {
            continue;
        }
        let options = proposals(doc, &key)?;
        if !field_value(&options).1 {
            continue;
        }
        let name = config
            .device(id)
            .map(|entry| entry.name.as_str())
            .unwrap_or("Device");
        let choices = options
            .into_iter()
            .filter_map(|option| option.value)
            .collect::<BTreeSet<_>>();
        conflicts.push(Conflict {
            key: key.clone(),
            label: format!("{name} · {field}"),
            choices: choices.into_iter().collect(),
        });
    }
    Ok(conflicts)
}

#[tauri::command]
pub(crate) fn config_sync_status(app: tauri::AppHandle) -> Result<Status, String> {
    let path = super::path(&app)?;
    let (local, _) = crate::frog_api::server::local_identity(&path)?;
    let _guard = super::lock(&path)?;
    let mut config = super::read_unlocked(&app, &path)?;
    let peer_ids: BTreeSet<_> = peers(&config)
        .map(|(_, id)| id)
        .filter(|id| *id != local)
        .collect();
    let connected = CONTACT
        .get()
        .and_then(|contact| contact.lock().ok())
        .is_some_and(|contact| {
            peer_ids.iter().any(|id| {
                contact
                    .get(id)
                    .is_some_and(|seen| seen.elapsed() < Duration::from_secs(30))
            })
        });
    let Some(mut store) = read_store(&path)? else {
        return Ok(Status {
            enabled: false,
            revision: None,
            local_revision: super::config_revision(&path)?,
            peer_count: peer_ids.len(),
            connected: false,
            conflicts: Vec::new(),
        });
    };
    recover(&path, &mut store, &mut config)?;
    let doc = load_doc(&store)?;
    Ok(Status {
        enabled: store.mode.enabled(),
        revision: Some(shared_revision(&doc)?),
        local_revision: super::config_revision(&path)?,
        peer_count: peer_ids.len(),
        connected: store.mode.enabled() && connected,
        conflicts: conflicts(&config, &doc)?,
    })
}

#[tauri::command]
pub(crate) fn configure_config_sync(app: tauri::AppHandle, enabled: bool) -> Result<(), String> {
    let path = super::path(&app)?;
    let _guard = super::lock(&path)?;
    let mut config = super::read_unlocked(&app, &path)?;
    let (mut store, mut doc) = match read_store(&path)? {
        Some(mut store) => {
            recover(&path, &mut store, &mut config)?;
            let doc = load_doc(&store)?;
            (store, doc)
        }
        None => new_doc(&config)?,
    };
    store.mode = if enabled { Mode::Active } else { Mode::Paused };
    capture(&config, &mut store, &mut doc)?;
    store.document = doc.save();
    if store.document.len() > LIMIT {
        return Err("Frog sync history exceeds the supported size".into());
    }
    save_store(&path, &store)
}

#[tauri::command]
pub(crate) fn resolve_config_sync(
    app: tauri::AppHandle,
    key: String,
    value: String,
) -> Result<(), String> {
    let path = super::path(&app)?;
    let _guard = super::lock(&path)?;
    let mut config = super::read_unlocked(&app, &path)?;
    let mut store = read_store(&path)?.ok_or("Frog sync is unavailable")?;
    recover(&path, &mut store, &mut config)?;
    let mut doc = load_doc(&store)?;
    capture(&config, &mut store, &mut doc)?;
    if !conflicts(&config, &doc)?
        .iter()
        .any(|conflict| conflict.key == key && conflict.choices.contains(&value))
    {
        return Err("This sync conflict has changed".into());
    }
    write_field(&mut doc, &key, Some(value), None)?;
    commit(&path, &mut store, &mut doc, &mut config)?;
    notify(&app);
    Ok(())
}

pub(crate) fn notify(app: &tauri::AppHandle) {
    use tauri::Emitter;
    super::refresh_after_replacement(app);
    let _ = app.emit("frog-config-replaced", ());
}

pub(crate) fn exchange(
    path: &Path,
    remote: Uuid,
    received: Option<&[u8]>,
) -> Result<(Vec<u8>, bool), String> {
    let _guard = super::lock(path)?;
    let mut store = read_store(path)?.ok_or("Frog sync is off")?;
    let mut config = super::read_file_unlocked(path)?.ok_or("Frog config is unavailable")?;
    if !store.mode.enabled() || !peers(&config).any(|(_, id)| id == remote) {
        return Err("This Frog is not an enabled sync peer".into());
    }
    let recovered = recover(path, &mut store, &mut config)?;
    let mut doc = load_doc(&store)?;
    let before = doc.get_heads();
    capture(&config, &mut store, &mut doc)?;
    if let Some(bytes) = received {
        let mut other = AutoCommit::load(bytes).map_err(|_| "Invalid Frog sync document")?;
        doc.merge(&mut other).map_err(error)?;
    }
    let changed = if doc.get_heads() == before && store.projection_version == PROJECTION_VERSION {
        recovered
    } else {
        commit(path, &mut store, &mut doc, &mut config)? || recovered
    };
    Ok((doc.save(), changed))
}

#[cfg(test)]
fn editable_export(path: &Path, config: &mut AppConfig) -> Result<String, String> {
    let (mut store, mut doc) = match read_store(path)? {
        Some(mut store) => {
            recover(path, &mut store, config)?;
            let doc = load_doc(&store)?;
            (store, doc)
        }
        None => new_doc(config)?,
    };
    capture(config, &mut store, &mut doc)?;
    commit(path, &mut store, &mut doc, config)?;
    let revision = Revision {
        heads: doc
            .get_heads()
            .into_iter()
            .map(|head| head.to_string())
            .collect(),
    };
    let mut output = toml::Table::new();
    output.insert("devices".into(), editable_devices(&doc)?);
    output.insert(
        REVISION_KEY.into(),
        toml::Value::try_from(revision).map_err(error)?,
    );
    toml::to_string_pretty(&output).map_err(error)
}

fn editable_devices(doc: &AutoCommit) -> Result<toml::Value, String> {
    let mut entries = Vec::new();
    for id in doc_ids(doc) {
        if removed(doc, &id)? {
            continue;
        }
        let value = |name: &str| resolved_field(doc, &format!("{id}/{name}"));
        let Some(kind) = value("type")? else { continue };
        let kind: String = serde_json::from_str(&kind).map_err(error)?;
        let Some(name) = value("name")? else { continue };
        let name: String = serde_json::from_str(&name).map_err(error)?;
        let mut settings = toml::Table::new();
        settings.insert("type".into(), toml::Value::String(kind.clone()));
        for (field, keys) in groups(&kind) {
            if let Some(value) = value(field)? {
                let values: serde_json::Map<String, serde_json::Value> =
                    serde_json::from_str(&value).map_err(error)?;
                for key in *keys {
                    if let Some(value) = values.get(*key) {
                        settings
                            .insert((*key).into(), toml::Value::try_from(value).map_err(error)?);
                    }
                }
            }
        }
        entries.push(toml::Value::Table(toml::Table::from_iter([
            ("id".into(), toml::Value::String(id)),
            ("name".into(), toml::Value::String(name)),
            ("settings".into(), toml::Value::Table(settings)),
        ])));
    }
    Ok(toml::Value::Array(entries))
}

fn parse_edits(devices: toml::Value) -> Result<Devices, String> {
    let entries = devices.as_array().ok_or("Expected a devices array")?;
    let mut result = Devices::new();
    for entry in entries {
        let id = entry
            .get("id")
            .and_then(toml::Value::as_str)
            .filter(|id| Uuid::parse_str(id).is_ok())
            .ok_or("Every edited device needs its UUID")?;
        let name = entry
            .get("name")
            .and_then(toml::Value::as_str)
            .filter(|name| !name.trim().is_empty() && name.len() <= 80)
            .ok_or("Device name must be 1 to 80 characters")?;
        let settings = entry
            .get("settings")
            .and_then(toml::Value::as_table)
            .ok_or("Device settings are missing")?;
        let kind = settings
            .get("type")
            .and_then(toml::Value::as_str)
            .ok_or("Device type is missing")?;
        if groups(kind).is_empty()
            || settings.keys().any(|key| {
                key != "type"
                    && !groups(kind)
                        .iter()
                        .any(|(_, keys)| keys.contains(&key.as_str()))
            })
        {
            return Err("This editable export contains an unsupported setting".into());
        }
        let mut fields = Fields::from([
            ("name".into(), serde_json::to_string(name).map_err(error)?),
            ("type".into(), serde_json::to_string(kind).map_err(error)?),
        ]);
        for (field, keys) in groups(kind) {
            let values = keys
                .iter()
                .filter_map(|key| settings.get(*key).map(|value| (*key, value)))
                .collect::<BTreeMap<_, _>>();
            fields.insert(
                (*field).into(),
                serde_json::to_string(&values).map_err(error)?,
            );
        }
        if result.insert(id.into(), fields).is_some() {
            return Err("Edited device IDs must be unique".into());
        }
    }
    Ok(result)
}

pub(super) fn import_edit(
    path: &Path,
    config: &mut AppConfig,
    source: &str,
) -> Result<bool, String> {
    let mut document: toml::Table = toml::from_str(source).map_err(|_| "Invalid Frog TOML")?;
    let Some(revision) = document.remove(REVISION_KEY) else {
        return Ok(false);
    };
    if document.keys().any(|key| key != "devices") {
        return Err("This editable TOML contains an unsupported top-level setting".into());
    }
    let revision: Revision = revision
        .try_into()
        .map_err(|_| "Invalid Frog export revision. Export a fresh copy.")?;
    let heads = revision
        .heads
        .iter()
        .map(|head| head.parse::<ChangeHash>())
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| "Invalid Frog export revision. Export a fresh copy.")?;
    let mut store =
        read_store(path)?.ok_or("Export a fresh editable config from this Frog first")?;
    recover(path, &mut store, config)?;
    let mut doc = load_doc(&store)?;
    if heads.is_empty()
        || heads
            .iter()
            .any(|head| doc.get_change_by_hash(head).is_none())
    {
        return Err(
            "This export revision is unavailable. Sync with a peer or export a fresh copy.".into(),
        );
    }
    capture(config, &mut store, &mut doc)?;
    let mut branch = doc.fork_at(&heads).map_err(|_| {
        "This export revision is unavailable. Sync with a peer or export a fresh copy."
    })?;
    let base = parse_edits(editable_devices(&branch)?)?;
    let edited = parse_edits(
        document
            .remove("devices")
            .ok_or("Expected a devices array")?,
    )?;
    if edited.iter().any(|(id, fields)| {
        base.get(id)
            .is_some_and(|original| original["type"] != fields["type"])
    }) {
        return Err("A device's type cannot be changed through an editable export".into());
    }
    let import_key = format!(
        "import/{}",
        hex::encode(Sha256::digest(
            serde_json::to_vec(&(&revision.heads, &edited)).map_err(error)?
        ))
    );
    if base != edited && doc.get(ROOT, &import_key).map_err(error)?.is_none() {
        validate_edit(config, &base, &edited)?;
        write_delta(&mut branch, &base, &edited)?;
        branch.put(ROOT, import_key, true).map_err(error)?;
        doc.merge(&mut branch).map_err(error)?;
    }
    commit(path, &mut store, &mut doc, config)?;
    Ok(true)
}

fn validate_edit(config: &AppConfig, base: &Devices, edited: &Devices) -> Result<(), String> {
    // Validate the editor's changes against the export, before adding concurrent changes.
    let mut validation = AutoCommit::new();
    write_delta(&mut validation, &Devices::new(), base)?;
    write_delta(&mut validation, base, edited)?;
    let mut projected = config.clone();
    project(&mut projected, &validation)?;
    let actual = snapshot(&projected)?;
    for (id, fields) in edited {
        let changed = fields
            .iter()
            .any(|(key, value)| base.get(id).and_then(|old| old.get(key)) != Some(value));
        if changed && actual.get(id) != Some(fields) {
            return Err(
                "One or more edited settings are invalid or need device credentials on this Frog"
                    .into(),
            );
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    const TV: &str = "c3060eaf-3abe-4d3d-8dcc-b663631c437b";

    fn fixture() -> AppConfig {
        super::super::parse(&format!(
            r#"
version = 1
[[devices]]
id = "{TV}"
name = "Living Room"
[devices.settings]
type = "tv"
tv_ip = "192.168.1.40"
tv_mac = "12:34:56:78:90:ab"
broadcast_ip = "192.168.1.255"
preferred_bluetooth_address = "00:00:00:00:00:00"
root_private_key = "local test credential"
"#
        ))
        .unwrap()
    }

    fn edit_address(config: &mut AppConfig, address: &str) {
        let DeviceSettings::Tv(tv) = &mut config.device_mut(TV).unwrap().settings else {
            panic!("expected a TV")
        };
        tv.tv_ip = address.into();
    }

    fn address(config: &AppConfig) -> &str {
        let DeviceSettings::Tv(tv) = &config.device(TV).unwrap().settings else {
            panic!("expected a TV")
        };
        &tv.tv_ip
    }

    fn exported(path: &Path, config: &mut AppConfig) -> String {
        super::super::write_file(path, config).unwrap();
        editable_export(path, config).unwrap()
    }

    #[test]
    fn versioned_import_merges_only_fields_changed_in_the_editor() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("frog.toml");
        let mut config = fixture();
        let export = exported(&path, &mut config);
        assert!(!export.contains("local test credential"));
        edit_address(&mut config, "192.168.1.41");
        let edited = export.replace("Living Room", "Den");
        assert!(import_edit(&path, &mut config, &edited).unwrap());
        assert_eq!(config.device(TV).unwrap().name, "Den");
        assert_eq!(address(&config), "192.168.1.41");
    }

    #[test]
    fn conflicting_addresses_keep_the_shared_value_and_merge_a_rename() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("frog.toml");
        let mut config = fixture();
        let export = exported(&path, &mut config);
        edit_address(&mut config, "192.168.1.41");
        let edited = export
            .replace("192.168.1.40", "192.168.1.42")
            .replace("Living Room", "Den");
        assert!(import_edit(&path, &mut config, &edited).unwrap());
        assert_eq!(config.device(TV).unwrap().name, "Den");
        assert_eq!(address(&config), "192.168.1.40");
        let doc = load_doc(&read_store(&path).unwrap().unwrap()).unwrap();
        let conflicts = conflicts(&config, &doc).unwrap();
        assert_eq!(conflicts.len(), 1);
        assert_eq!(conflicts[0].choices.len(), 2);
    }

    #[test]
    fn malformed_settings_do_not_commit_partial_imports() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("frog.toml");
        let mut config = fixture();
        let export = exported(&path, &mut config);
        let edited = export
            .replace("192.168.1.40", "garbage")
            .replace("Living Room", "Den");
        assert!(import_edit(&path, &mut config, &edited).is_err());
        assert_eq!(config.device(TV).unwrap().name, "Living Room");
        assert_eq!(
            super::super::read_file(&path)
                .unwrap()
                .device(TV)
                .unwrap()
                .name,
            "Living Room"
        );
    }

    #[test]
    fn a_late_rename_cannot_resurrect_a_removed_device() {
        let mut config = fixture();
        let (_, mut original) = new_doc(&config).unwrap();
        let base = snapshot(&config).unwrap();
        let mut deleted = original.fork();
        write_delta(&mut deleted, &base, &Devices::new()).unwrap();
        config.device_mut(TV).unwrap().name = "Den".into();
        write_delta(&mut original, &base, &snapshot(&config).unwrap()).unwrap();
        original.merge(&mut deleted).unwrap();
        project(&mut config, &original).unwrap();
        assert!(config.devices.is_empty());
    }

    #[test]
    fn repeated_offline_edits_still_keep_the_latest_shared_address_on_conflict() {
        let mut config = fixture();
        let (_, mut left) = new_doc(&config).unwrap();
        let base = snapshot(&config).unwrap();
        let mut right = left.fork();
        edit_address(&mut config, "192.168.1.41");
        let first = snapshot(&config).unwrap();
        write_delta(&mut left, &base, &first).unwrap();
        left.commit();
        edit_address(&mut config, "192.168.1.42");
        write_delta(&mut left, &first, &snapshot(&config).unwrap()).unwrap();
        edit_address(&mut config, "192.168.1.43");
        write_delta(&mut right, &base, &snapshot(&config).unwrap()).unwrap();
        left.merge(&mut right).unwrap();
        project(&mut config, &left).unwrap();
        assert_eq!(address(&config), "192.168.1.40");
    }

    fn replica(dir: &Path, name: &str, peers: &[Uuid]) -> PathBuf {
        let path = dir.join(name);
        let mut config = fixture();
        for peer in peers {
            config.devices.push(DeviceEntry {
                id: Uuid::new_v4().to_string(),
                name: "Peer".into(),
                settings: serde_json::from_value(serde_json::json!({
                    "type": "frog", "host": "127.0.0.1", "port": 47921, "peer_id": peer,
                    "mac": "", "broadcast": "255.255.255.255"
                }))
                .unwrap(),
            });
        }
        super::super::write_file(&path, &config).unwrap();
        let (mut store, mut doc) = new_doc(&config).unwrap();
        store.mode = Mode::Active;
        store.document = doc.save();
        save_store(&path, &store).unwrap();
        path
    }

    #[test]
    fn config_revision_counts_all_saved_changes_without_sync() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("frog.toml");
        let mut config = fixture();
        let legacy = super::super::serialize(&config).unwrap();
        fs::write(&path, &legacy).unwrap();
        assert_eq!(super::super::config_revision(&path).unwrap(), 1);

        config.device_mut(TV).unwrap().name = "Renamed TV".into();
        super::super::write_file(&path, &config).unwrap();
        config.device_executor_mode = super::super::DeviceExecutorMode::Never;
        super::super::write_file(&path, &config).unwrap();
        assert_eq!(super::super::config_revision(&path).unwrap(), 3);

        super::super::write_file(&path, &config).unwrap();
        assert_eq!(super::super::config_revision(&path).unwrap(), 3);
        assert!(!super::super::export_file(&path)
            .unwrap()
            .contains("_frog_config_revision"));
    }

    #[test]
    fn shared_revision_matches_current_settings_after_independent_renames() {
        let mut config = fixture();
        let (mut store, mut edited) = new_doc(&config).unwrap();
        let old_revision = shared_revision(&edited).unwrap();

        // A legacy install can have an independent seed for the same device settings.
        let mut peer = AutoCommit::new();
        write_delta(&mut peer, &Devices::new(), &snapshot(&config).unwrap()).unwrap();
        assert_eq!(shared_revision(&peer).unwrap(), old_revision);
        for name in ["First rename", "Final rename"] {
            config.device_mut(TV).unwrap().name = name.into();
            capture(&config, &mut store, &mut edited).unwrap();
        }
        peer.merge(&mut edited).unwrap();
        let mut projected = fixture();
        project(&mut projected, &peer).unwrap();
        assert_eq!(projected.device(TV).unwrap().name, "Final rename");
        assert!(conflicts(&projected, &peer).unwrap().is_empty());
        assert_eq!(
            shared_revision(&peer).unwrap(),
            shared_revision(&edited).unwrap()
        );
        assert_ne!(shared_revision(&peer).unwrap(), old_revision);
    }

    #[test]
    fn edits_travel_through_a_third_peer_without_a_hub() {
        let phone = TempDir::new().unwrap();
        let pc = TempDir::new().unwrap();
        let mac = TempDir::new().unwrap();
        let [phone_id, pc_id, mac_id] = std::array::from_fn(|_| Uuid::new_v4());
        let phone = replica(phone.path(), "frog.toml", &[pc_id]);
        let pc = replica(pc.path(), "frog.toml", &[phone_id, mac_id]);
        let mac = replica(mac.path(), "frog.toml", &[pc_id]);

        let source = exchange(&phone, pc_id, None).unwrap().0;
        exchange(&pc, phone_id, Some(&source)).unwrap();
        let source = exchange(&pc, mac_id, None).unwrap().0;
        exchange(&mac, pc_id, Some(&source)).unwrap();

        super::super::update_file(&phone, |config| {
            config.device_mut(TV)?.name = "Phone edit".into();
            Ok(())
        })
        .unwrap();
        let source = exchange(&phone, pc_id, None).unwrap().0;
        exchange(&pc, phone_id, Some(&source)).unwrap();
        let source = exchange(&pc, mac_id, None).unwrap().0;
        exchange(&mac, pc_id, Some(&source)).unwrap();
        assert!(exchange(&mac, phone_id, None).is_err());
        assert_eq!(
            super::super::read_file(&mac)
                .unwrap()
                .device(TV)
                .unwrap()
                .name,
            "Phone edit"
        );
    }
}
