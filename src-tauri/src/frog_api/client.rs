use super::{credentials::decode_key, Action, HostState, PeerInfo};
use crate::devices::{
    frog::FrogConfig,
    power::{PowerAction, PowerResult},
};
use serde::{de::DeserializeOwned, Deserialize};
use std::{net::Ipv6Addr, time::Duration};
use uuid::Uuid;

pub(crate) fn validate_token(token: &str) -> Result<(), String> {
    decode_key(token)
        .map(|_| ())
        .ok_or_else(|| "Paste the 64-character API token from the receiving Frog’s settings".into())
}

pub(super) fn http_client(request_timeout: Duration) -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .retry(reqwest::retry::never())
        .connect_timeout(Duration::from_secs(4))
        .timeout(request_timeout)
        .build()
        .map_err(|error| error.to_string())
}

pub(crate) struct PeerClient<'a> {
    config: &'a FrogConfig,
    client: reqwest::Client,
    base: String,
}

impl<'a> PeerClient<'a> {
    pub fn new(config: &'a FrogConfig) -> Result<Self, String> {
        validate_token(&config.token)?;
        let host = &config.host;
        let authority = if host.parse::<Ipv6Addr>().is_ok() {
            format!("[{host}]:{}", config.port)
        } else {
            format!("{host}:{}", config.port)
        };
        let client = http_client(Duration::from_secs(15))?;
        Ok(Self {
            config,
            client,
            base: format!("http://{authority}/v1"),
        })
    }

    pub async fn identify(&self) -> Result<PeerInfo, String> {
        let peer: PeerInfo = self.read("peer").await?;
        if peer.api_version != 1 {
            return Err("This Frog uses a different API version".into());
        }
        self.verify_id(peer.id)?;
        Ok(peer)
    }

    pub async fn state(&self) -> Result<HostState, String> {
        let state: HostState = self.read("devices/self/state").await?;
        self.verify_id(state.peer_id)?;
        Ok(state)
    }

    fn verify_id(&self, id: Uuid) -> Result<(), String> {
        if self.config.peer_id.is_some_and(|expected| expected != id) {
            return Err("The address belongs to a different Frog instance".into());
        }
        Ok(())
    }

    async fn read<T: DeserializeOwned>(&self, path: &str) -> Result<T, String> {
        let response = self
            .client
            .get(format!("{}/{path}", self.base))
            .timeout(Duration::from_secs(5))
            .bearer_auth(&self.config.token)
            .send()
            .await
            .map_err(|error| format!("Could not connect to Frog: {error}"))?;
        decode(response).await
    }

    pub async fn power(&self, action: PowerAction) -> Result<PowerResult, String> {
        let state = self.state().await?;
        if !state.actions.contains(&action) {
            return Err("This Frog host does not support the requested power action".into());
        }
        let response = self
            .client
            .post(format!("{}/devices/self/actions", self.base))
            .bearer_auth(&self.config.token)
            .json(&Action::from_power(action))
            .send()
            .await;
        match response {
            Ok(response) if response.status().is_success() => {
                // A successful power transition can cut the connection before the body arrives.
                Ok(response
                    .json::<PowerReply>()
                    .await
                    .map_or(PowerResult::Unconfirmed, |reply| reply.result))
            }
            Ok(response) => decode::<PowerReply>(response)
                .await
                .map(|reply| reply.result),
            Err(error) if error.is_connect() => Err(format!("Could not connect to Frog: {error}")),
            Err(_) => Ok(PowerResult::Unconfirmed),
        }
    }
}

#[derive(Deserialize)]
struct PowerReply {
    result: PowerResult,
}

#[derive(Deserialize)]
struct ErrorReply {
    error: String,
}

async fn decode<T: DeserializeOwned>(response: reqwest::Response) -> Result<T, String> {
    let status = response.status();
    if status.is_success() {
        response
            .json()
            .await
            .map_err(|_| "Invalid response from Frog".into())
    } else {
        Err(response
            .json::<ErrorReply>()
            .await
            .map(|reply| reply.error)
            .unwrap_or_else(|_| format!("Frog request failed ({status})")))
    }
}
