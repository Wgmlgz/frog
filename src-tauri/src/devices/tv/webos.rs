//! LG webOS SSAP and network-input sockets. Only call from blocking workers.
use super::TvConfig;
use anyhow::{bail, ensure, Context, Result};
use openssl::ssl::{SslConnector, SslMethod, SslStream, SslVerifyMode};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    net::{IpAddr, SocketAddr, TcpStream},
    sync::Mutex,
    time::{Duration, Instant},
};
use tungstenite::{client, http::Uri, Message, WebSocket};

type Socket = WebSocket<SslStream<TcpStream>>;
const IO_TIMEOUT: Duration = Duration::from_secs(5);
const POWER_STATE: &str = "com.webos.service.tvpower/power/getPowerState";
const POINTER: &str = "com.webos.service.networkinput/getPointerInputSocket";

#[derive(Clone)]
pub(crate) struct Pairing {
    pub key: String,
    pub pin: String,
}

fn connect(addr: SocketAddr, path: &str, expected: &str) -> Result<(Socket, String)> {
    let stream = TcpStream::connect_timeout(&addr, IO_TIMEOUT).context("Cannot reach TV")?;
    stream.set_read_timeout(Some(IO_TIMEOUT))?;
    stream.set_write_timeout(Some(IO_TIMEOUT))?;
    stream.set_nodelay(true)?;
    // webOS uses a self-signed certificate. Check its public key before sending
    // any WebSocket data, trusting the first pairing or legacy key migration.
    let mut builder = SslConnector::builder(SslMethod::tls())?;
    builder.set_verify(SslVerifyMode::NONE);
    let tls = builder
        .build()
        .connect(&addr.ip().to_string(), stream)
        .map_err(|_| anyhow::anyhow!("TV TLS handshake failed"))?;
    let cert = tls
        .ssl()
        .peer_certificate()
        .context("Missing TV certificate")?;
    let pin = hex::encode(Sha256::digest(cert.public_key()?.public_key_to_der()?));
    ensure!(
        expected.is_empty() || expected == pin,
        "TV certificate changed. Check its address and pair again."
    );
    let (ws, _) = client(format!("wss://{addr}{path}"), tls)
        .map_err(|_| anyhow::anyhow!("TV WebSocket handshake failed"))?;
    Ok((ws, pin))
}

fn receive(ws: &mut Socket, deadline: Instant) -> Result<Value> {
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        ensure!(!left.is_zero(), "TV response timed out");
        ws.get_ref().get_ref().set_read_timeout(Some(left))?;
        match ws.read().context("TV did not respond")? {
            Message::Text(text) => {
                let response: Value = serde_json::from_str(&text)?;
                if response["type"] == "error" || response["payload"]["returnValue"] == false {
                    bail!(
                        "webOS: {}",
                        response["error"]
                            .as_str()
                            .or_else(|| response["payload"]["errorText"].as_str())
                            .unwrap_or("Request rejected")
                    );
                }
                return Ok(response);
            }
            Message::Close(_) => bail!("TV closed the connection"),
            Message::Ping(_) | Message::Pong(_) => continue,
            _ => bail!("Unexpected TV response"),
        }
    }
}

fn registration(key: &str) -> Value {
    // Retain the signed registration identity from bscpylgtv (manifest.LICENSE.txt).
    let manifest: Value =
        serde_json::from_str(include_str!("manifest.json")).expect("static webOS manifest");
    json!({"type":"register","id":"register_0","payload":{
        "client-key":(!key.is_empty()).then_some(key), "forcePairing":false,
        "pairingType":"PROMPT", "manifest":manifest
    }})
}

fn pointer_path(url: &str, addr: SocketAddr) -> Result<String> {
    let uri: Uri = url.parse()?;
    ensure!(
        uri.scheme_str() == Some("wss")
            && uri.authority().map(|a| a.as_str()) == Some(addr.to_string().as_str()),
        "Unexpected TV input socket address"
    );
    Ok(uri
        .path_and_query()
        .context("Missing TV input path")?
        .to_string())
}

struct Session {
    addr: SocketAddr,
    pairing: Pairing,
    control: Socket,
    input: Option<Socket>,
    last_used: Instant,
    sequence: u64,
}

impl Session {
    fn open(addr: SocketAddr, key: &str, pin: &str) -> Result<Self> {
        let (mut control, pin) = connect(addr, "/", pin)?;
        control.send(Message::text(registration(key).to_string()))?;
        let mut result = receive(&mut control, Instant::now() + IO_TIMEOUT)?;
        if result["type"] == "response" && result["payload"]["pairingType"] == "PROMPT" {
            result = receive(&mut control, Instant::now() + Duration::from_secs(45))
                .context("Approve the pairing request on the TV")?;
        }
        ensure!(result["type"] == "registered", "TV registration failed");
        let key = result["payload"]["client-key"]
            .as_str()
            .filter(|s| !s.is_empty())
            .context("TV did not return a pairing key")?
            .to_owned();
        Ok(Self {
            addr,
            pairing: Pairing { key, pin },
            control,
            input: None,
            last_used: Instant::now(),
            sequence: 0,
        })
    }

    fn send(&mut self, endpoint: &str) -> Result<()> {
        self.sequence += 1;
        let msg = json!({"id": self.sequence.to_string(), "type":"request", "uri":format!("ssap://{endpoint}"),"payload":{}});
        self.control.send(Message::text(msg.to_string()))?;
        Ok(())
    }

    fn query(&mut self, endpoint: &str) -> Result<Value> {
        self.send(endpoint)?;
        let mut response = receive(&mut self.control, Instant::now() + IO_TIMEOUT)?;
        ensure!(
            response["type"] == "response" && response["id"] == self.sequence.to_string(),
            "Unexpected webOS reply"
        );
        Ok(response["payload"].take())
    }

    fn input(&mut self) -> Result<&mut Socket> {
        if self.input.is_none() {
            let payload = self.query(POINTER)?;
            let path = pointer_path(
                payload["socketPath"]
                    .as_str()
                    .context("TV input unavailable")?,
                self.addr,
            )?;
            self.input = Some(connect(self.addr, &path, &self.pairing.pin)?.0);
        }
        Ok(self.input.as_mut().unwrap())
    }
}

pub(super) fn pair(ip: IpAddr) -> Result<Pairing> {
    Ok(Session::open(SocketAddr::new(ip, 3001), "", "")?.pairing)
}

// Serialize button presses, including Android background controls. Take the
// session out while using it so every error drops both sockets automatically.
static REMOTE: Mutex<Option<Session>> = Mutex::new(None);

pub(super) fn press(
    config: &TvConfig,
    button: &str,
    save: impl FnOnce(&Pairing) -> Result<(), String>,
) -> Result<()> {
    press_at(
        SocketAddr::new(config.tv_ip.parse()?, 3001),
        config,
        button,
        save,
    )
}

fn press_at(
    addr: SocketAddr,
    config: &TvConfig,
    button: &str,
    save: impl FnOnce(&Pairing) -> Result<(), String>,
) -> Result<()> {
    let mut cache = REMOTE
        .lock()
        .map_err(|_| anyhow::anyhow!("TV remote unavailable"))?;
    let previous = cache.take().filter(|s| {
        s.addr == addr
            && s.pairing.key == config.webos_client_key
            && s.pairing.pin == config.webos_pin
            && s.last_used.elapsed() < Duration::from_secs(15)
    });
    // Only reconnect before dispatch. Replaying a power or navigation command
    // after an ambiguous write could reverse or duplicate the user's action.
    let mut session = match previous.and_then(|mut s| s.query(POWER_STATE).is_ok().then_some(s)) {
        Some(s) => s,
        _ => Session::open(addr, &config.webos_client_key, &config.webos_pin)?,
    };
    if session.pairing.key != config.webos_client_key || session.pairing.pin != config.webos_pin {
        save(&session.pairing).map_err(anyhow::Error::msg)?;
    }
    if matches!(button, "POWER" | "POWER_OFF") {
        // webOS may close the socket immediately on shutdown.
        return session.send("system/turnOff");
    }
    session
        .input()?
        .send(Message::text(format!("type:button\nname:{button}\n\n")))?;
    session.last_used = Instant::now();
    *cache = Some(session);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registration_preserves_pairing_identity() {
        assert!(registration("")["payload"]["client-key"].is_null());
        assert_eq!(registration("saved")["payload"]["client-key"], "saved");
        assert_eq!(registration("")["payload"]["pairingType"], "PROMPT");
    }

    #[test]
    fn input_stays_on_the_registered_tv() {
        let addr = "192.0.2.1:3001".parse().unwrap();
        assert_eq!(
            pointer_path("wss://192.0.2.1:3001/input?q=1", addr).unwrap(),
            "/input?q=1"
        );
        assert!(pointer_path("wss://192.0.2.2:3001/input", addr).is_err());
        assert!(pointer_path("ws://192.0.2.1:3001/input", addr).is_err());
    }

    #[test]
    fn pairing_buttons_and_shutdown_over_tls() -> Result<()> {
        use openssl::{
            asn1::Asn1Time, hash::MessageDigest, pkey::PKey, rsa::Rsa, ssl::SslAcceptor, x509::X509,
        };
        use std::net::TcpListener;

        let key = PKey::from_rsa(Rsa::generate(2048)?)?;
        let mut cert = X509::builder()?;
        cert.set_pubkey(&key)?;
        cert.set_not_before(Asn1Time::days_from_now(0)?.as_ref())?;
        cert.set_not_after(Asn1Time::days_from_now(1)?.as_ref())?;
        cert.sign(&key, MessageDigest::sha256())?;
        let mut tls = SslAcceptor::mozilla_intermediate(SslMethod::tls())?;
        tls.set_private_key(&key)?;
        tls.set_certificate(&cert.build())?;
        let tls = tls.build();
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let addr = listener.local_addr()?;
        let server = std::thread::spawn(move || -> Result<()> {
            let accept = || -> Result<Socket> {
                let (stream, _) = listener.accept()?;
                stream.set_read_timeout(Some(IO_TIMEOUT))?;
                Ok(tungstenite::accept(tls.accept(stream)?).unwrap())
            };
            let mut control = accept()?;
            let request = receive(&mut control, Instant::now() + IO_TIMEOUT)?;
            assert_eq!(request, registration(""));
            control.send(Message::text(
                r#"{"type":"response","payload":{"pairingType":"PROMPT"}}"#,
            ))?;
            control.send(Message::text(
                r#"{"type":"registered","payload":{"client-key":"test-key"}}"#,
            ))?;
            let pointer = receive(&mut control, Instant::now() + IO_TIMEOUT)?;
            assert_eq!(pointer["uri"], format!("ssap://{POINTER}"));
            control.send(Message::text(
                json!({"type":"response", "id":pointer["id"],
                "payload":{"socketPath":format!("wss://{addr}/input")}})
                .to_string(),
            ))?;
            let mut input = accept()?;
            for button in ["ENTER", "LEFT"] {
                assert_eq!(
                    input.read()?.to_text()?,
                    format!("type:button\nname:{button}\n\n")
                );
                let probe = receive(&mut control, Instant::now() + IO_TIMEOUT)?;
                assert_eq!(probe["uri"], format!("ssap://{POWER_STATE}"));
                control.send(Message::text(
                    json!({"type":"response","id":probe["id"],"payload":{"state":"Active"}})
                        .to_string(),
                ))?;
            }
            let off = receive(&mut control, Instant::now() + IO_TIMEOUT)?;
            assert_eq!(off["uri"], "ssap://system/turnOff");
            Ok(())
        });
        let mut config = TvConfig::default();
        let mut saved = None;
        press_at(addr, &config, "ENTER", |p| {
            saved = Some(p.clone());
            Ok(())
        })?;
        let saved = saved.context("Registration was not persisted")?;
        assert_eq!(saved.key, "test-key");
        assert!(!saved.pin.is_empty());
        config.webos_client_key = saved.key;
        config.webos_pin = saved.pin;
        press_at(addr, &config, "LEFT", |_| panic!("unexpected pairing"))?;
        press_at(addr, &config, "POWER_OFF", |_| panic!("unexpected pairing"))?;
        server.join().unwrap()
    }

    #[test]
    #[ignore = "needs a powered-on paired TV and FROG_TV_CONFIG"]
    fn live_remote_read_only() -> Result<()> {
        let source = std::fs::read_to_string(std::env::var("FROG_TV_CONFIG")?)?;
        let store = crate::config::parse(&source).map_err(anyhow::Error::msg)?;
        let config = store
            .devices
            .iter()
            .find_map(|d| match &d.settings {
                crate::config::DeviceSettings::Tv(c) => Some(c),
                _ => None,
            })
            .context("No TV")?;
        ensure!(!config.webos_client_key.is_empty(), "Pair the TV first");
        let mut s = Session::open(
            SocketAddr::new(config.tv_ip.parse()?, 3001),
            &config.webos_client_key,
            &config.webos_pin,
        )?;
        ensure!(
            s.pairing.key == config.webos_client_key,
            "Pairing key changed"
        );
        println!("TV state {}", s.query(POWER_STATE)?["state"]);
        s.input()?;
        ensure!(
            s.query(POWER_STATE)?["state"].is_string(),
            "Missing power state"
        );
        Ok(())
    }
}
