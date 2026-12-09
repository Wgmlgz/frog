use crate::config::{self, AppConfig, DeviceEntry, DeviceSettings, DeviceSummary};
use reqwest::{Client, Method};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::time::Duration;
use tauri::{AppHandle, Manager};
use tauri_plugin_clipboard_manager::ClipboardExt;
use tauri_plugin_opener::OpenerExt;
use uuid::Uuid;

use super::gate_media::Media;

const BASE: &str = "https://core.internal.intelpark.ru/api/v1/old_person_v2/";
const MAX_JSON: usize = 2 * 1024 * 1024;

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) struct IntelparkAccount {
    phone: String,
    hash: String,
}

impl IntelparkAccount {
    pub(crate) fn validate(&self) -> Result<(), String> {
        if self.phone.is_empty()
            || !self.phone.bytes().all(|c| c.is_ascii_digit())
            || self.hash.is_empty()
            || !self.hash.bytes().all(|c| c.is_ascii_graphic())
        {
            return Err("Invalid Intelpark credentials".into());
        }
        Ok(())
    }

    fn from_store(store: &AppConfig) -> Result<&Self, String> {
        store
            .intelpark
            .as_ref()
            .ok_or_else(|| "Sign in to Intelpark first".into())
    }

    async fn request(
        &self,
        operation: &str,
        method: Method,
        query: &[(&str, &str)],
        body: Option<Value>,
    ) -> Result<Value, String> {
        request(
            &self.phone,
            Some(&self.hash),
            operation,
            method,
            query,
            body,
        )
        .await
    }

    async fn list(&self, operation: &str) -> Result<Vec<Value>, String> {
        let data = self.request(operation, Method::GET, &[], None).await?;
        let rows = data
            .as_array()
            .filter(|rows| rows.iter().all(Value::is_object))
            .ok_or("Intelpark returned an unexpected list")?;
        Ok(rows.clone())
    }

    async fn action(
        &self,
        operation: &str,
        method: Method,
        query: &[(&str, &str)],
        body: Option<Value>,
    ) -> Result<(), String> {
        let result = self.request(operation, method, query, body).await?;
        match result.get("result").and_then(Value::as_bool) {
            Some(true) => Ok(()),
            Some(false) => Err(upstream_error(&result, "Intelpark rejected the command")),
            None => Err("Intelpark returned an unexpected action response".into()),
        }
    }

    async fn open_gate(&self, gate_id: i32) -> Result<(), String> {
        self.action(
            "open_gate",
            Method::GET,
            &[("gateId", &gate_id.to_string())],
            None,
        )
        .await
    }

    async fn gates(&self) -> Result<Vec<Gate>, String> {
        let mut gates = Vec::new();
        for group in self.list("get_gates").await? {
            let property = group["name"]
                .as_str()
                .ok_or("Missing Intelpark property name")?;
            for gate in group["gates"].as_array().ok_or("Missing Intelpark gates")? {
                let gate_id = gate["gid"]
                    .as_i64()
                    .or_else(|| gate["gid"].as_str()?.parse().ok())
                    .and_then(|id| i32::try_from(id).ok())
                    .filter(|id| *id > 0)
                    .ok_or("Invalid Intelpark gate ID")?;
                gates.push(Gate {
                    gate_id,
                    name: gate["name"]
                        .as_str()
                        .ok_or("Missing Intelpark gate name")?
                        .to_owned(),
                    property: property.to_owned(),
                    phone: gate["phone"]
                        .as_str()
                        .map(str::trim)
                        .filter(|phone| !phone.is_empty())
                        .map(str::to_owned),
                    snapshot: gate["snapshotImage"].as_str().map(str::to_owned),
                    stream: is_enabled(&gate["liveCam"])
                        .then(|| gate["liveUrl"].as_str().map(str::to_owned))
                        .flatten(),
                });
            }
        }
        Ok(gates)
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct GateSettings {
    pub(crate) phone: String,
    pub(crate) gate_id: i32,
    pub(crate) property: String,
}

impl GateSettings {
    pub(crate) fn validate(&self) -> Result<(), String> {
        if self.phone.is_empty()
            || !self.phone.bytes().all(|c| c.is_ascii_digit())
            || self.gate_id < 1
        {
            return Err("Invalid Intelpark gate settings".into());
        }
        Ok(())
    }
}

struct Gate {
    gate_id: i32,
    name: String,
    property: String,
    phone: Option<String>,
    snapshot: Option<String>,
    stream: Option<String>,
}

fn is_enabled(value: &Value) -> bool {
    value.as_i64() == Some(1) || value.as_str() == Some("1") || value.as_bool() == Some(true)
}

impl Gate {
    fn view(&self, app: &AppHandle, device_id: Option<&str>) -> Value {
        let media = app.state::<Media>();
        let snapshot = self.snapshot.as_deref().and_then(|url| media.snapshot(url));
        let stream = self.stream.as_deref().and_then(|url| media.stream(url));
        json!({
            "gateId": self.gate_id, "name": self.name, "property": self.property,
            "phone": self.phone, "canDial": self.dial_number().is_some(),
            "deviceId": device_id, "snapshot": snapshot, "stream": stream,
        })
    }

    fn dial_number(&self) -> Option<String> {
        let phone = self.phone.as_deref()?;
        if let Ok(phone) = normalize_phone(phone) {
            return Some(format!("+{phone}"));
        }
        let dial: String = phone
            .chars()
            .filter(|c| !c.is_whitespace() && !".()-".contains(*c))
            .collect();
        let digits = dial.strip_prefix('+').unwrap_or(&dial);
        (digits.len() >= 3 && digits.len() <= 15 && digits.bytes().all(|c| c.is_ascii_digit()))
            .then_some(dial)
    }
}

pub(super) fn client() -> Result<Client, String> {
    Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(15))
        .build()
        .map_err(|_| "Could not initialize the Intelpark connection".into())
}

pub(super) async fn collect(
    mut response: reqwest::Response,
    limit: usize,
) -> Result<Vec<u8>, String> {
    let mut body = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| "Intelpark connection failed")?
    {
        if body.len() + chunk.len() > limit {
            return Err("Intelpark response was too large".into());
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

async fn request(
    phone: &str,
    hash: Option<&str>,
    operation: &str,
    method: Method,
    query: &[(&str, &str)],
    body: Option<Value>,
) -> Result<Value, String> {
    let mut request = client()?
        .request(method, format!("{BASE}{operation}"))
        .header("Accept", "application/json")
        .query(&[("phone", phone), ("client", "3.6.2")])
        .query(query);
    if let Some(hash) = hash {
        request = request.query(&[("hash", hash)]);
    }
    if let Some(body) = body {
        request = request
            .header("Content-Type", "application/json")
            .body(serde_json::to_vec(&body).map_err(|_| "Could not encode the Intelpark request")?);
    }
    let response = request
        .send()
        .await
        .map_err(|_| "Intelpark connection failed")?;
    if !response.status().is_success() {
        return Err(format!(
            "Intelpark returned HTTP {}",
            response.status().as_u16()
        ));
    }
    serde_json::from_slice(&collect(response, MAX_JSON).await?)
        .map_err(|_| "Intelpark returned invalid JSON".into())
}

fn upstream_error(data: &Value, fallback: &str) -> String {
    let errors = data["errors"]
        .as_array()
        .map(|errors| {
            errors
                .iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join(" ")
        })
        .unwrap_or_default();
    if errors.trim().is_empty() {
        fallback.into()
    } else {
        errors.trim().chars().take(500).collect()
    }
}

fn normalize_phone(raw: &str) -> Result<String, String> {
    let raw = raw.trim();
    let international = raw.starts_with('+');
    let number = raw.strip_prefix('+').unwrap_or(raw);
    if raw.len() <= 48
        && number
            .chars()
            .all(|c| c.is_ascii_digit() || c.is_whitespace() || ".()-".contains(c))
    {
        let digits: String = number.chars().filter(char::is_ascii_digit).collect();
        match (international, digits.len(), digits.as_bytes().first()) {
            (_, 11, Some(b'7')) => return Ok(digits),
            (false, 11, Some(b'8')) => return Ok(format!("7{}", &digits[1..])),
            (false, 10, _) => return Ok(format!("7{digits}")),
            _ => {}
        }
    }
    Err("Enter a +7 phone number, for example +7 (999) 123-45-67".into())
}

fn gate_settings<'a>(store: &'a AppConfig, device_id: &str) -> Result<&'a GateSettings, String> {
    let DeviceSettings::Gate(settings) = &store.device(device_id)?.settings else {
        return Err("Selected device is not an Intelpark gate".into());
    };
    if IntelparkAccount::from_store(store)?.phone != settings.phone {
        return Err("Sign in with the Intelpark account that added this gate".into());
    }
    Ok(settings)
}

pub(crate) fn openable_gate_ids(store: &AppConfig) -> Result<Vec<&str>, String> {
    let account = IntelparkAccount::from_store(store)?;
    let mut ids: Vec<_> = store
        .devices
        .iter()
        .filter_map(|device| match &device.settings {
            DeviceSettings::Gate(settings) if settings.phone == account.phone => {
                Some(device.id.as_str())
            }
            _ => None,
        })
        .collect();
    ids.sort_unstable();
    if ids.is_empty() {
        return Err("Add a gate for this Intelpark account in Frog first".into());
    }
    Ok(ids)
}

pub(crate) async fn open_gates(
    store: &AppConfig,
    confirmed_ids: &[String],
) -> Result<Value, String> {
    if openable_gate_ids(store)? != confirmed_ids {
        return Err("Saved gates changed. Review the current gate list and try again.".into());
    }
    let account = IntelparkAccount::from_store(store)?;
    let mut requests = tokio::task::JoinSet::new();
    for id in confirmed_ids {
        let gate_id = gate_settings(store, id)?.gate_id;
        let account = account.clone();
        requests.spawn(async move { account.open_gate(gate_id).await });
    }
    let mut accepted = 0;
    while let Some(result) = requests.join_next().await {
        if matches!(result, Ok(Ok(()))) {
            accepted += 1;
        }
    }
    Ok(json!({"accepted": accepted, "total": confirmed_ids.len()}))
}

async fn find_gate(store: &AppConfig, device_id: &str) -> Result<Gate, String> {
    let settings = gate_settings(store, device_id)?;
    IntelparkAccount::from_store(store)?
        .gates()
        .await?
        .into_iter()
        .find(|gate| gate.gate_id == settings.gate_id)
        .ok_or_else(|| "This gate is no longer assigned to the Intelpark account".into())
}

fn saved_gate_id<'a>(store: &'a AppConfig, phone: &str, gate_id: i32) -> Option<&'a str> {
    store.devices.iter().find(|device| matches!(&device.settings,
        DeviceSettings::Gate(settings) if settings.phone == phone && settings.gate_id == gate_id
    )).map(|device| device.id.as_str())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PassDetails {
    object_id: i32,
    amount: i32,
    from: String,
    to: String,
    phone: String,
    car_number: String,
}

fn calendar_date(value: &str) -> bool {
    if value.len() != 10
        || !value.is_ascii()
        || &value[4..5] != "-"
        || &value[7..8] != "-"
        || !value
            .bytes()
            .enumerate()
            .all(|(index, c)| index == 4 || index == 7 || c.is_ascii_digit())
    {
        return false;
    }
    let (Ok(year), Ok(month), Ok(day)) = (
        value[..4].parse::<u32>(),
        value[5..7].parse::<u32>(),
        value[8..].parse::<u32>(),
    ) else {
        return false;
    };
    let days = match month {
        2 if year % 400 == 0 || (year % 4 == 0 && year % 100 != 0) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        _ => 0,
    };
    year > 0 && (1..=days).contains(&day)
}

impl PassDetails {
    fn payload(self) -> Result<Value, String> {
        if self.object_id < 1 || self.amount < 1 {
            return Err("Choose a property and a positive number of uses".into());
        }
        if !calendar_date(&self.from) || !calendar_date(&self.to) || self.from > self.to {
            return Err("Choose a valid date range".into());
        }
        let mut body = json!({"objectId": self.object_id, "amount": self.amount, "from": self.from, "to": self.to});
        if !self.phone.trim().is_empty() {
            body["phone"] = json!(normalize_phone(&self.phone)?);
        }
        let plate = self.car_number.trim();
        if !plate.is_empty() {
            if plate.chars().count() > 16 || plate.chars().any(char::is_control) {
                return Err("Enter a valid vehicle plate".into());
            }
            body["carNumber"] = json!(plate);
        }
        Ok(body)
    }
}

#[derive(Deserialize)]
#[serde(
    tag = "type",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub(crate) enum GateRequest {
    Account,
    RequestCode { phone: String },
    Login { phone: String, code: String },
    Logout,
    CheckAccount,
    Gates,
    AddGates { gate_ids: Vec<i32> },
    Gate { device_id: String },
    OpenGate { device_id: String },
    OpenableGates,
    OpenGates { device_ids: Vec<String> },
    GatePhone { device_id: String, dial: bool },
    Properties,
    Passes,
    CreatePass { details: PassDetails },
    DeletePass { id: i32 },
    Notifications,
    UpdateNotification { id: String, read: bool },
    RegisterPush { token: String },
    CopyPass { text: String },
}

#[tauri::command]
pub(crate) async fn intelpark(app: AppHandle, request: GateRequest) -> Result<Value, String> {
    let store = config::read(&app)?;
    match request {
        GateRequest::Account => Ok(json!({"phone": store.intelpark.map(|account| account.phone)})),
        GateRequest::RequestCode { phone } => {
            let phone = normalize_phone(&phone)?;
            let result =
                self::request(&phone, None, "get_auth_code", Method::GET, &[], None).await?;
            if result["sent"].as_bool() != Some(true) {
                return Err(upstream_error(
                    &result,
                    "Intelpark did not confirm sending the login code",
                ));
            }
            Ok(json!(result["successMessage"].as_str()))
        }
        GateRequest::Login { phone, code } => {
            let phone = normalize_phone(&phone)?;
            if code.is_empty() || code.len() > 12 || !code.bytes().all(|c| c.is_ascii_digit()) {
                return Err("Enter the numeric SMS code".into());
            }
            let result = self::request(
                &phone,
                None,
                "get_auth_hash",
                Method::GET,
                &[("code", &code)],
                None,
            )
            .await?;
            let account = serde_json::from_value::<IntelparkAccount>(result.clone())
                .map_err(|_| upstream_error(&result, "Intelpark did not accept the login code"))?;
            account.validate()?;
            config::update(&app, |current| {
                if current.intelpark != store.intelpark {
                    return Err("The Intelpark account changed. Try signing in again.".into());
                }
                current.intelpark = Some(account);
                Ok(())
            })?;
            app.state::<Media>().clear();
            Ok(Value::Null)
        }
        GateRequest::Logout => {
            config::update(&app, |current| {
                current.intelpark = None;
                Ok(())
            })?;
            app.state::<Media>().clear();
            Ok(Value::Null)
        }
        GateRequest::CheckAccount => {
            let data = IntelparkAccount::from_store(&store)?
                .request("check_auth", Method::GET, &[], None)
                .await?;
            let auth = data["auth"]
                .as_bool()
                .or_else(|| data["auth"].as_str().map(|value| value != "unauth"))
                .ok_or("Intelpark returned an unexpected account response")?;
            Ok(json!(auth))
        }
        GateRequest::Gates => {
            let account = IntelparkAccount::from_store(&store)?;
            let gates = account.gates().await?;
            Ok(json!(gates
                .iter()
                .map(|gate| json!({
                    "gateId": gate.gate_id, "name": gate.name, "property": gate.property,
                    "deviceId": saved_gate_id(&store, &account.phone, gate.gate_id)
                }))
                .collect::<Vec<_>>()))
        }
        GateRequest::AddGates { gate_ids } => {
            let account = IntelparkAccount::from_store(&store)?;
            let available = account.gates().await?;
            let added = config::update(&app, |current| {
                if current.intelpark.as_ref() != Some(account) {
                    return Err("The Intelpark account changed. Reload the gate list.".into());
                }
                let mut devices = Vec::new();
                for gate_id in gate_ids {
                    if saved_gate_id(current, &account.phone, gate_id).is_some() {
                        continue;
                    }
                    let gate = available
                        .iter()
                        .find(|gate| gate.gate_id == gate_id)
                        .ok_or("Intelpark no longer lists one of the selected gates")?;
                    let name: String = gate
                        .name
                        .trim()
                        .chars()
                        .scan(0, |bytes, ch| {
                            *bytes += ch.len_utf8();
                            (*bytes <= 80).then_some(ch)
                        })
                        .collect();
                    let entry = DeviceEntry {
                        id: Uuid::new_v4().to_string(),
                        name: if name.is_empty() {
                            format!("Gate {gate_id}")
                        } else {
                            name
                        },
                        settings: DeviceSettings::Gate(GateSettings {
                            phone: account.phone.clone(),
                            gate_id,
                            property: gate.property.clone(),
                        }),
                    };
                    devices.push(DeviceSummary::from(&entry));
                    current.devices.push(entry);
                }
                Ok(devices)
            })?;
            Ok(json!(added))
        }
        GateRequest::Gate { device_id } => {
            let gate = find_gate(&store, &device_id).await?;
            Ok(gate.view(&app, Some(&device_id)))
        }
        GateRequest::OpenGate { device_id } => {
            let gate = gate_settings(&store, &device_id)?;
            IntelparkAccount::from_store(&store)?
                .open_gate(gate.gate_id)
                .await?;
            Ok(Value::Null)
        }
        GateRequest::OpenableGates => Ok(json!(openable_gate_ids(&store)?)),
        GateRequest::OpenGates { device_ids } => open_gates(&store, &device_ids).await,
        GateRequest::GatePhone { device_id, dial } => {
            let gate = find_gate(&store, &device_id).await?;
            if dial {
                let number = gate
                    .dial_number()
                    .ok_or("This gate has no dialable number")?;
                app.opener()
                    .open_url(format!("tel:{number}"), None::<&str>)
                    .map_err(|_| "Could not open the phone dialer")?;
            } else {
                app.clipboard()
                    .write_text(gate.phone.ok_or("This gate has no phone number")?)
                    .map_err(|_| "Could not copy the gate number")?;
            }
            Ok(Value::Null)
        }
        GateRequest::Properties => Ok(json!(
            IntelparkAccount::from_store(&store)?
                .list("get_objects")
                .await?
        )),
        GateRequest::Passes => Ok(json!(
            IntelparkAccount::from_store(&store)?.list("pass").await?
        )),
        GateRequest::Notifications => Ok(json!(
            IntelparkAccount::from_store(&store)?
                .list("notifications")
                .await?
        )),
        GateRequest::CreatePass { details } => {
            IntelparkAccount::from_store(&store)?
                .action("pass", Method::PUT, &[], Some(details.payload()?))
                .await?;
            Ok(Value::Null)
        }
        GateRequest::DeletePass { id } => {
            if id < 1 {
                return Err("Invalid pass ID".into());
            }
            IntelparkAccount::from_store(&store)?
                .action("pass", Method::DELETE, &[("id", &id.to_string())], None)
                .await?;
            Ok(Value::Null)
        }
        GateRequest::UpdateNotification { id, read } => {
            if id.is_empty()
                || id.len() > 160
                || id.contains('/')
                || id.chars().any(char::is_control)
            {
                return Err("Invalid Intelpark notification ID".into());
            }
            let (operation, method) = if read {
                ("set_notification_viewed", Method::PUT)
            } else {
                ("notifications", Method::DELETE)
            };
            IntelparkAccount::from_store(&store)?
                .action(operation, method, &[("id", &id)], None)
                .await?;
            Ok(Value::Null)
        }
        GateRequest::RegisterPush { token } => {
            if token.is_empty()
                || token.len() > 4096
                || !token.bytes().all(|c| c.is_ascii_graphic())
            {
                return Err("Enter a valid Firebase registration token".into());
            }
            IntelparkAccount::from_store(&store)?
                .action(
                    "set_push_token",
                    Method::PUT,
                    &[],
                    Some(json!({"token": token})),
                )
                .await?;
            Ok(Value::Null)
        }
        GateRequest::CopyPass { text } => {
            app.clipboard()
                .write_text(text)
                .map_err(|_| "Could not copy the guest pass")?;
            Ok(Value::Null)
        }
    }
}
