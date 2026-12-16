use crate::config::{self, DeviceEntry, DeviceSettings, DeviceSummary};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use reqwest::{Client, Method};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::time::Duration;
use tauri::AppHandle;
use uuid::Uuid;

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct PixelConfig {
    address: Ipv4Addr,
    port: u16,
    token: String,
}

impl PixelConfig {
    pub(crate) fn address(&self) -> String {
        SocketAddr::new(IpAddr::V4(self.address), self.port).to_string()
    }

    pub(crate) fn validate(&self) -> Result<(), String> {
        if !self.address.is_private()
            || self.port == 0
            || self.token.len() != 64
            || !self.token.bytes().all(|value| value.is_ascii_hexdigit())
        {
            return Err("Invalid Pixel address or connection code".into());
        }
        Ok(())
    }

    fn from_code(code: &str, address: Option<Ipv4Addr>) -> Result<Self, String> {
        let code = code
            .trim()
            .strip_prefix("frog-pixel:")
            .filter(|code| code.len() <= 12000)
            .ok_or("Paste the Frog connection code from the Pixel setup")?;
        let bytes = URL_SAFE_NO_PAD
            .decode(code)
            .map_err(|_| "Invalid Pixel connection code")?;
        let mut settings: Self =
            serde_json::from_slice(&bytes).map_err(|_| "Invalid Pixel connection code")?;
        if let Some(address) = address {
            settings.address = address;
        }
        settings.validate()?;
        Ok(settings)
    }

    async fn request(
        &self,
        method: Method,
        endpoint: &str,
        body: Option<Value>,
        lease: Option<&str>,
    ) -> Result<Value, String> {
        let client = Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(3))
            .timeout(Duration::from_secs(6))
            .build()
            .map_err(|_| "Could not configure the Pixel connection")?;
        let mut call = client
            .request(
                method,
                format!("http://{}{endpoint}", self.address()),
            )
            .bearer_auth(&self.token);
        if let Some(body) = body {
            call = call.json(&body);
        }
        if let Some(lease) = lease {
            call = call.header("X-Frog-Call-Lease", lease);
        }
        let response = call.send().await.map_err(|_| {
            format!(
                "Could not connect to the Pixel at {}",
                self.address()
            )
        })?;
        let status = response.status();
        let data: Value = response
            .json()
            .await
            .map_err(|_| "Invalid Pixel response")?;
        if status.is_success() {
            Ok(data)
        } else {
            Err(data
                .get("error")
                .and_then(Value::as_str)
                .unwrap_or("Pixel rejected the request")
                .into())
        }
    }
}

fn settings(app: &AppHandle, id: &str) -> Result<PixelConfig, String> {
    match &config::read(app)?.device(id)?.settings {
        DeviceSettings::Pixel(pixel) => Ok(pixel.clone()),
        _ => Err("Selected device is not a Pixel".into()),
    }
}

#[tauri::command]
pub(crate) async fn add_pixel(
    app: AppHandle,
    name: String,
    code: String,
    address: Option<Ipv4Addr>,
) -> Result<DeviceSummary, String> {
    let name = name.trim().to_owned();
    if name.is_empty() || name.len() > 80 {
        return Err("Device name must be 1 to 80 characters".into());
    }
    let pixel = PixelConfig::from_code(&code, address)?;
    pixel.request(Method::GET, "/v1/status", None, None).await?;
    config::update(&app, move |store| {
        if store.devices.iter().any(|entry| {
            matches!(&entry.settings, DeviceSettings::Pixel(existing)
                if existing.token.eq_ignore_ascii_case(&pixel.token))
        }) {
            return Err("This Pixel is already in Frog".into());
        }
        let entry = DeviceEntry {
            id: Uuid::new_v4().to_string(),
            name,
            settings: DeviceSettings::Pixel(pixel),
        };
        let summary = DeviceSummary::from(&entry);
        store.devices.push(entry);
        Ok(summary)
    })
}

#[tauri::command]
pub(crate) fn update_pixel(
    app: AppHandle,
    device_id: String,
    name: String,
    address: Ipv4Addr,
) -> Result<DeviceSummary, String> {
    let name = name.trim().to_owned();
    config::update(&app, move |store| {
        let entry = store.device_mut(&device_id)?;
        let DeviceSettings::Pixel(pixel) = &mut entry.settings else {
            return Err("Selected device is not a Pixel".into());
        };
        pixel.address = address;
        entry.name = name;
        Ok(DeviceSummary::from(&*entry))
    })
}

#[tauri::command]
pub(crate) async fn pixel_status(app: AppHandle, device_id: String) -> Result<Value, String> {
    settings(&app, &device_id)?
        .request(Method::GET, "/v1/status", None, None)
        .await
}

#[tauri::command]
pub(crate) async fn pixel_inbox(app: AppHandle, device_id: String) -> Result<Value, String> {
    settings(&app, &device_id)?
        .request(Method::GET, "/v1/sms", None, None)
        .await
}

#[tauri::command]
pub(crate) async fn pixel_send_sms(
    app: AppHandle,
    device_id: String,
    id: String,
    number: String,
    text: String,
) -> Result<Value, String> {
    if Uuid::parse_str(&id).is_err() || number.len() > 21 || text.len() > 4000 {
        return Err("Invalid SMS".into());
    }
    settings(&app, &device_id)?
        .request(
            Method::POST,
            "/v1/sms",
            Some(json!({ "id": id, "number": number, "text": text })),
            None,
        )
        .await
}

#[tauri::command]
pub(crate) async fn pixel_arm(app: AppHandle, device_id: String) -> Result<Value, String> {
    settings(&app, &device_id)?
        .request(Method::POST, "/v1/call/arm", None, None)
        .await
}

#[tauri::command]
pub(crate) async fn pixel_audio(
    app: AppHandle,
    device_id: String,
    lease: String,
    uplink: String,
) -> Result<Value, String> {
    if Uuid::parse_str(&lease).is_err() || uplink.len() > 8540 {
        return Err("Invalid call audio frame".into());
    }
    settings(&app, &device_id)?
        .request(
            Method::POST,
            "/v1/call/audio",
            Some(json!({ "uplink": uplink })),
            Some(&lease),
        )
        .await
}

#[tauri::command]
pub(crate) async fn pixel_end(
    app: AppHandle,
    device_id: String,
    lease: String,
) -> Result<Value, String> {
    if Uuid::parse_str(&lease).is_err() {
        return Err("Invalid call controller".into());
    }
    settings(&app, &device_id)?
        .request(Method::POST, "/v1/call/end", None, Some(&lease))
        .await
}
