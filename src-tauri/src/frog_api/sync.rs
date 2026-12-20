use super::{
    client::{PeerClient, Route},
    credentials::Credentials,
    internal, settings_path, ApiError, ApiResult, Controller,
};
use crate::config::full_sync as store;
use futures::StreamExt;
use hyper::{body::Bytes, header, Method, StatusCode};
use std::{sync::Arc, time::Duration};
use uuid::Uuid;

const INTERVAL: Duration = Duration::from_secs(8);
pub(super) const CONTENT_TYPE: &str = "application/vnd.frog.sync-v2";

pub(super) async fn run(controller: Arc<Controller>) {
    let mut interval = tokio::time::interval(INTERVAL);
    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        interval.tick().await;
        let path = controller.config_path.clone();
        let Ok(Ok((local, targets))) = tokio::task::spawn_blocking(move || {
            let local = Credentials::read(&settings_path(&path))?.id;
            store::targets(&path).map(|targets| (local, targets))
        })
        .await
        else {
            continue;
        };
        futures::stream::iter(targets)
            .for_each_concurrent(3, |peer| {
                let controller = &controller;
                async move {
                    if let Some(id) = peer.peer_id {
                        if connect(controller, &peer, local, id).await.is_ok() {
                            store::report(id);
                        }
                    }
                }
            })
            .await;
    }
}

async fn connect(
    controller: &Controller,
    peer: &crate::devices::frog::FrogConfig,
    local: Uuid,
    remote: Uuid,
) -> ApiResult<()> {
    let api = PeerClient::new(peer).map_err(internal)?;
    let relay_peer = peer
        .relay_peer_id
        .as_deref()
        .ok_or_else(|| internal("Missing encrypted relay peer ID"))?;
    let document = exchange(controller, remote, relay_peer.to_owned(), None).await?;
    let mut body = local.as_bytes().to_vec();
    body.extend_from_slice(&document);
    let headers = header::HeaderMap::from_iter([(
        header::CONTENT_TYPE,
        header::HeaderValue::from_static(CONTENT_TYPE),
    )]);
    let reply = api
        .request(
            Method::POST,
            "/v1/config",
            headers,
            body.into(),
            Some(Route::Relay),
        )
        .await
        .map_err(internal)?;
    if !reply.status.is_success() {
        return Err(ApiError(
            reply.status,
            "Peer config sync is unavailable".into(),
        ));
    }
    if reply
        .headers
        .get(header::CONTENT_TYPE)
        .is_none_or(|value| value != CONTENT_TYPE)
    {
        return Err(ApiError(
            StatusCode::BAD_GATEWAY,
            "Invalid Frog sync response".into(),
        ));
    }
    exchange(controller, remote, relay_peer.to_owned(), Some(reply.body)).await?;
    Ok(())
}

pub(super) async fn receive(
    controller: &Controller,
    relay_peer: libp2p::PeerId,
    body: Bytes,
) -> ApiResult<Vec<u8>> {
    let peer = body
        .get(..16)
        .and_then(|bytes| Uuid::from_slice(bytes).ok())
        .ok_or_else(|| ApiError(StatusCode::BAD_REQUEST, "Missing Frog sync peer ID".into()))?;
    let document = (body.len() > 16).then(|| body.slice(16..));
    let reply = exchange(controller, peer, relay_peer.to_string(), document).await?;
    store::report(peer);
    Ok(reply)
}

async fn exchange(
    controller: &Controller,
    peer: Uuid,
    relay_peer: String,
    received: Option<Bytes>,
) -> ApiResult<Vec<u8>> {
    let path = controller.config_path.clone();
    let (document, changed) = tokio::task::spawn_blocking(move || {
        store::exchange(&path, peer, &relay_peer, received.as_deref())
    })
    .await
    .map_err(internal)?
    .map_err(|error| ApiError(StatusCode::CONFLICT, error))?;
    if changed {
        if let Some(app) = &controller.app {
            crate::config::sync::notify(app);
        } else {
            controller.media.clear();
        }
    }
    Ok(document)
}
