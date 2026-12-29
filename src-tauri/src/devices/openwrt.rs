use crate::config::{self, DeviceEntry, DeviceSettings, DeviceSummary};
use reqwest::blocking::Client;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::time::Duration;
use uuid::Uuid;

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct OpenWrtConfig { pub host: String, pub port: u16, pub username: String, pub password: String }
#[derive(Serialize)] pub(crate) struct OpenWrtSettings { pub host:String, pub port:u16, pub username:String, pub has_password:bool }
#[derive(Deserialize)] pub(crate) struct OpenWrtSettingsInput { pub host:String, pub port:u16, pub username:String, pub password:String }
#[derive(Serialize)] pub(crate) struct OpenWrtStatus { pub online: bool, pub board: Option<String>, pub firmware: Option<String>, pub uptime: Option<u64>, pub load: Option<Vec<u64>>, pub memory: Option<Value>, pub storage: Option<Value>, pub wan: Option<Value>, pub public_ip: Option<String>, pub clients: Vec<Value> }

fn client() -> Result<Client,String> { Client::builder().danger_accept_invalid_certs(true).timeout(Duration::from_secs(8)).build().map_err(|e|e.to_string()) }
fn call(cfg:&OpenWrtConfig, session:&str, object:&str, method:&str, params:Value)->Result<Value,String>{
 let body=json!({"jsonrpc":"2.0","id":1,"method":"call","params":[session,object,method,params]});
 let url=format!("https://{}:{}/ubus",cfg.host,cfg.port); let v:Value=client()?.post(url).json(&body).send().map_err(|e|e.to_string())?.json().map_err(|e|e.to_string())?;
 if v.get("error").is_some(){return Err(v["error"]["message"].as_str().unwrap_or("OpenWrt RPC error").into())}; if v["result"][0].as_i64()!=Some(0){return Err("OpenWrt RPC request failed".into())}; Ok(v["result"][1].clone())
}
fn status(cfg:&OpenWrtConfig)->Result<OpenWrtStatus,String>{
 let login=call(cfg,"00000000000000000000000000000000","session","login",json!({"username":cfg.username,"password":cfg.password}))?; let s=login["ubus_rpc_session"].as_str().ok_or("OpenWrt login returned no session")?;
 let board=call(cfg,s,"system","board",json!({})).ok(); let info=call(cfg,s,"system","info",json!({})).ok(); let ifaces=call(cfg,s,"network.interface","dump",json!({})).ok(); let leases=call(cfg,s,"luci-rpc","getDHCPLeases",json!({})).ok(); let mounts=call(cfg,s,"luci","getMountPoints",json!({})).ok(); let storage=mounts.and_then(|x|x["result"].as_array().and_then(|items|items.iter().find(|item| item["mount"].as_str()==Some("/")).and_then(|item| { let total=item["size"].as_u64()?; let free=item["free"].as_u64().or_else(|| item["avail"].as_u64())?; Some(json!({"total":total,"free":free,"used":total.saturating_sub(free)})) })));
 let public_ip=ifaces.as_ref().and_then(|v|v["interface"].as_array()).and_then(|xs|xs.iter().find(|x|x["interface"].as_str()==Some("wan"))).and_then(|x|x["ipv4-address"].as_array()).and_then(|x|x.first()).and_then(|x|x["address"].as_str()).map(str::to_owned);
 Ok(OpenWrtStatus{online:true,board:board.as_ref().and_then(|x|x["model"].as_str().or(x["system"].as_str())).map(str::to_owned),firmware:board.as_ref().and_then(|x|x["release"]["description"].as_str()).map(str::to_owned),uptime:info.as_ref().and_then(|x|x["uptime"].as_u64()),load:info.as_ref().and_then(|x|x["load"].as_array()).map(|x|x.iter().filter_map(Value::as_u64).collect()),memory:info.as_ref().and_then(|x|x.get("memory")).cloned(),storage,wan:ifaces.clone(),public_ip,clients:leases.and_then(|x|x["dhcp_leases"].as_array().cloned()).unwrap_or_default()})
}
fn load(path:&std::path::Path,id:&str)->Result<OpenWrtConfig,String>{match &config::read_file(path)?.device(id)?.settings{DeviceSettings::OpenWrt(x)=>Ok(x.clone()),_ =>Err("Selected device is not OpenWrt".into())}}

#[tauri::command] pub(crate) fn get_openwrt_settings(app:tauri::AppHandle,device_id:String)->Result<OpenWrtSettings,String>{let c=load(&config::path(&app)?,&device_id)?;Ok(OpenWrtSettings{host:c.host,port:c.port,username:c.username,has_password:!c.password.is_empty()})}
#[tauri::command] pub(crate) async fn save_openwrt(app:tauri::AppHandle,device_id:Option<String>,name:String,settings:OpenWrtSettingsInput)->Result<DeviceSummary,String>{let path=config::path(&app)?;let prev=device_id.as_deref().map(|x|load(&path,x)).transpose()?;let password=if settings.password.is_empty(){prev.as_ref().map(|x|x.password.clone()).unwrap_or_default()}else{settings.password};let c=OpenWrtConfig{host:settings.host.trim().into(),port:settings.port,username:settings.username.trim().into(),password};let _=tauri::async_runtime::spawn_blocking({let c=c.clone();move||status(&c)}).await.map_err(|e|e.to_string())??;let entry=DeviceEntry{id:device_id.clone().unwrap_or_else(||Uuid::new_v4().to_string()),name:name.trim().into(),settings:DeviceSettings::OpenWrt(c)};config::update(&app,|s|{if let Some(id)=device_id{let d=s.device_mut(&id)?;d.name=entry.name.clone();d.settings=entry.settings.clone();Ok(DeviceSummary::from(&*d))}else{s.devices.push(entry.clone());Ok(DeviceSummary::from(&entry))}})}
#[tauri::command] pub(crate) async fn openwrt_state(app:tauri::AppHandle,device_id:String)->Result<OpenWrtStatus,String>{let c=load(&config::path(&app)?,&device_id)?;tauri::async_runtime::spawn_blocking(move||status(&c)).await.map_err(|e|e.to_string())?}
