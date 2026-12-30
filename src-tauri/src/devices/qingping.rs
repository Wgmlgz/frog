use crate::config::{self, DeviceEntry, DeviceSettings, DeviceSummary};
use rumqttc::{AsyncClient, Event, Incoming, MqttOptions, QoS};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::Duration,
};
use tauri::{AppHandle, Manager, State};
use uuid::Uuid;

#[derive(Clone, Deserialize, Serialize, PartialEq, Eq)]
pub(crate) struct Settings {
    pub host: String,
    port: u16,
    topic: String,
}

impl Settings {
    pub(crate) fn validate(&self) -> Result<(), String> {
        if self.host.is_empty() || self.host.contains(char::is_whitespace) || self.port == 0 {
            return Err("Enter a broker hostname or IP address and a valid port".into());
        }
        if self.topic.is_empty() || self.topic.len() > 1024 || self.topic.contains(['#', '+', '\0'])
        {
            return Err("Enter the monitor’s exact MQTT upload topic".into());
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, PartialEq)]
struct QingpingReading {
    timestamp: u32,
    temperature_c: f32,
    humidity_percent: f32,
    co2_ppm: u16,
}

// Qingping public binary MQTT protocol v2, TLV 0x85, sensor format 4.
fn parse_payload(payload: &[u8]) -> Option<QingpingReading> {
    let [b'C', b'G', b'A'..=b'D', low, high, rest @ ..] = payload else {
        return None;
    };
    let len = usize::from(u16::from_le_bytes([*low, *high]));
    let (records, checksum) = rest.split_at_checked(len)?;
    let checksum = u16::from_le_bytes(checksum.try_into().ok()?);
    let expected = payload[..len + 5]
        .iter()
        .fold(0u16, |sum, &byte| sum.wrapping_add(u16::from(byte)));
    if checksum != expected {
        return None;
    }
    let mut records = records;
    let mut latest: Option<QingpingReading> = None;
    while !records.is_empty() {
        let [key, low, high, rest @ ..] = records else {
            return None;
        };
        let (data, remaining) =
            rest.split_at_checked(usize::from(u16::from_le_bytes([*low, *high])))?;
        records = remaining;
        if *key != 0x85 {
            continue;
        }
        for sample in data.chunks_exact(11) {
            if sample[4] != 4 || [sample[6], sample[8], sample[10]].contains(&0xf0) {
                continue;
            }
            let reading = QingpingReading {
                timestamp: u32::from_le_bytes(sample[..4].try_into().ok()?),
                temperature_c: f32::from(i16::from_le_bytes([sample[5], sample[6]])) / 10.0,
                humidity_percent: f32::from(u16::from_le_bytes([sample[7], sample[8]])) / 10.0,
                co2_ppm: u16::from_le_bytes([sample[9], sample[10]]),
            };
            if latest
                .as_ref()
                .is_none_or(|current| reading.timestamp >= current.timestamp)
            {
                latest = Some(reading);
            }
        }
    }
    latest
}

#[derive(Clone, Default, Serialize)]
pub(crate) struct Status {
    connected: bool,
    reading: Option<QingpingReading>,
}

struct Subscription {
    settings: Settings,
    status: Arc<Mutex<Status>>,
    task: tauri::async_runtime::JoinHandle<()>,
}

#[derive(Default)]
pub(crate) struct Subscriptions(Mutex<HashMap<String, Subscription>>);

async fn subscribe(settings: Settings, status: Arc<Mutex<Status>>) {
    let mut options = MqttOptions::new(
        Uuid::new_v4().simple().to_string(),
        settings.host,
        settings.port,
    );
    options.set_keep_alive(Duration::from_secs(25));
    let (client, mut events) = AsyncClient::new(options, 8);
    loop {
        match events.poll().await {
            Ok(Event::Incoming(Incoming::ConnAck(_))) => {
                if client
                    .subscribe(&settings.topic, QoS::AtMostOnce)
                    .await
                    .is_err()
                {
                    return;
                }
            }
            Ok(Event::Incoming(Incoming::SubAck(ack))) => {
                status.lock().unwrap().connected = ack
                    .return_codes
                    .contains(&rumqttc::SubscribeReasonCode::Success(QoS::AtMostOnce));
            }
            Ok(Event::Incoming(Incoming::Publish(message))) if message.topic == settings.topic => {
                if let Some(reading) = parse_payload(&message.payload) {
                    let mut current = status.lock().unwrap();
                    if current
                        .reading
                        .as_ref()
                        .is_none_or(|last| reading.timestamp >= last.timestamp)
                    {
                        current.reading = Some(reading);
                    }
                }
            }
            Ok(_) => {}
            Err(_) => {
                status.lock().unwrap().connected = false;
                tokio::time::sleep(Duration::from_secs(3)).await;
            }
        }
    }
}

pub(crate) async fn monitor(app: AppHandle) {
    loop {
        if let Ok(store) = config::read(&app) {
            let devices: HashMap<_, _> = store
                .devices
                .into_iter()
                .filter_map(|device| match device.settings {
                    DeviceSettings::Qingping(settings) => Some((device.id, settings)),
                    _ => None,
                })
                .collect();
            let state = app.state::<Subscriptions>();
            let mut active = state.0.lock().unwrap();
            active.retain(|id, subscription| {
                let keep = devices.get(id) == Some(&subscription.settings);
                if !keep {
                    subscription.task.abort();
                }
                keep
            });
            for (id, settings) in devices {
                active.entry(id).or_insert_with(|| {
                    let status = Arc::new(Mutex::new(Status::default()));
                    let task =
                        tauri::async_runtime::spawn(subscribe(settings.clone(), status.clone()));
                    Subscription {
                        settings,
                        status,
                        task,
                    }
                });
            }
        }
        tokio::time::sleep(Duration::from_secs(2)).await;
    }
}

#[tauri::command]
pub(crate) fn qingping_status(state: State<'_, Subscriptions>, device_id: String) -> Status {
    state
        .0
        .lock()
        .unwrap()
        .get(&device_id)
        .map(|item| item.status.lock().unwrap().clone())
        .unwrap_or_default()
}

#[tauri::command]
pub(crate) fn qingping_settings(app: AppHandle, device_id: String) -> Result<Settings, String> {
    match &config::read(&app)?.device(&device_id)?.settings {
        DeviceSettings::Qingping(settings) => Ok(settings.clone()),
        _ => Err("Selected device is not a Qingping monitor".into()),
    }
}

#[tauri::command]
pub(crate) fn save_qingping(
    app: AppHandle,
    device_id: Option<String>,
    name: String,
    mut settings: Settings,
) -> Result<DeviceSummary, String> {
    settings.host = settings.host.trim().into();
    settings.topic = settings.topic.trim().into();
    settings.validate()?;
    config::update(&app, |store| {
        if store.devices.iter().any(|device| {
            Some(&device.id) != device_id.as_ref()
                && matches!(&device.settings, DeviceSettings::Qingping(saved) if saved == &settings)
        }) {
            return Err("This Qingping topic is already configured".into());
        }
        let name = name.trim().into();
        let settings = DeviceSettings::Qingping(settings);
        if let Some(id) = device_id {
            let device = store.device_mut(&id)?;
            if !matches!(device.settings, DeviceSettings::Qingping(_)) {
                return Err("Selected device is not a Qingping monitor".into());
            }
            device.name = name;
            device.settings = settings;
            return Ok(DeviceSummary::from(&*device));
        }
        let entry = DeviceEntry {
            id: Uuid::new_v4().to_string(),
            name,
            settings,
        };
        let summary = DeviceSummary::from(&entry);
        store.devices.push(entry);
        Ok(summary)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_captured_report() {
        let payload = hex::decode(concat!(
            "4347415f00850b0097e0346b0409012c019a033802005d00610000110500312e392e39",
            "810200220189020052018a040046040000650100c16401006474020000007004000d000000",
            "2c0100008b010001710400b5170000980600416d6f674f531d010000d510"
        ))
        .unwrap();
        assert_eq!(
            parse_payload(&payload),
            Some(QingpingReading {
                timestamp: 1798627479,
                temperature_c: 26.5,
                humidity_percent: 30.0,
                co2_ppm: 922,
            })
        );
        assert_eq!(parse_payload(&payload[..payload.len() - 1]), None);
        let mut corrupt = payload;
        corrupt[5] ^= 1;
        assert_eq!(parse_payload(&corrupt), None);
    }
}
