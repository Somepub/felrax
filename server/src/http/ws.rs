//! Browser adapter for the same relay used by gRPC.

use super::{HttpState, request_permit};
use crate::{
    ServerConfig,
    relay::{QueuedEnvelope, RelayHandle, SubscriberId},
    subscriptions::{ClientFilter, SubscriptionAccess},
    unix_seconds,
    validation::{ByteRateWindow, RateWindow},
};
use axum::{
    body::Bytes,
    extract::{
        State, WebSocketUpgrade,
        ws::{Message, WebSocket},
    },
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::IntoResponse,
};
use felrax_network_engine::{
    RELAY_WEBSOCKET_PROTOCOL,
    proto::message::{Ack, RelayFrame, SubscriptionAck, relay_frame::Body},
};
use futures::{Sink, SinkExt as _, StreamExt as _};
use prost::Message as _;
use serde::Deserialize;
use std::{sync::Arc, time::Duration};
use tokio::{
    sync::{OwnedSemaphorePermit, mpsc},
    time,
};

const AUTH_LIMIT: usize = 16 * 1024;
// Tags, a uint32 request ID and the nested message length fit in this allowance.
const FRAME_OVERHEAD_LIMIT: usize = 16;

#[derive(Clone)]
pub(super) struct Config {
    allowed_origins: Arc<[HeaderValue]>,
    enforce_origin: bool,
    max_message_bytes: usize,
    messages_per_second: u32,
    bytes_per_second: u64,
}

impl Config {
    pub(super) fn new(config: &ServerConfig, allowed_origins: Vec<HeaderValue>) -> Self {
        Self {
            allowed_origins: allowed_origins.into(),
            enforce_origin: config.enforce_websocket_origin,
            max_message_bytes: config.max_message_bytes,
            messages_per_second: config.max_messages_per_connection_per_second,
            bytes_per_second: config.max_bytes_per_connection_per_second,
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Credentials {
    groups: Vec<String>,
    device_key: String,
    device_auth: String,
}

pub(super) async fn upgrade(
    State(state): State<HttpState>,
    headers: HeaderMap,
    upgrade: WebSocketUpgrade,
) -> Result<impl IntoResponse, (StatusCode, String)> {
    if state.websocket.enforce_origin
        && let Some(origin) = headers.get(header::ORIGIN)
        && !state.websocket.allowed_origins.contains(origin)
    {
        return Err((
            StatusCode::FORBIDDEN,
            "WebSocket origin is not allowed".into(),
        ));
    }
    let upgrade = upgrade.protocols([RELAY_WEBSOCKET_PROTOCOL]);
    if upgrade.selected_protocol().is_none() {
        return Err((
            StatusCode::BAD_REQUEST,
            format!("WebSocket requires {RELAY_WEBSOCKET_PROTOCOL}"),
        ));
    }
    let permit = request_permit(&state)?;
    let limit = state
        .websocket
        .max_message_bytes
        .saturating_add(FRAME_OVERHEAD_LIMIT)
        .max(AUTH_LIMIT);
    Ok(upgrade
        .max_message_size(limit)
        .max_frame_size(limit)
        .on_upgrade(move |socket| session(socket, state, permit)))
}

async fn authenticate(
    socket: &mut WebSocket,
    relay: &RelayHandle,
) -> Result<(SubscriptionAccess, u64), String> {
    let Some(Ok(Message::Text(frame))) = socket.recv().await else {
        return Err("missing device credentials".into());
    };
    if frame.len() > AUTH_LIMIT {
        return Err("device credentials exceed size limit".into());
    }
    let credentials: Credentials =
        serde_json::from_str(frame.as_str()).map_err(|error| error.to_string())?;
    let filter = ClientFilter::parse(
        Some(&credentials.groups.join(",")),
        Some(&credentials.device_key),
        Some(&credentials.device_auth),
        unix_seconds(),
    )?;
    if filter.device_signing_public_key.is_empty() {
        return Err("missing device proof".into());
    }
    let expiry = credentials
        .device_auth
        .get(..16)
        .and_then(|value| u64::from_str_radix(value, 16).ok())
        .ok_or("invalid device proof expiry")?;
    Ok((relay.authorize(filter).await?, expiry))
}

async fn session(mut socket: WebSocket, state: HttpState, permit: OwnedSemaphorePermit) {
    let Ok(Ok((access, expiry))) = time::timeout(
        Duration::from_secs(5),
        authenticate(&mut socket, &state.relay),
    )
    .await
    else {
        let _ = write(&mut socket, Message::Close(None)).await;
        return;
    };
    let Ok((id, live)) = state.relay.subscribe(Some(access.clone())).await else {
        let _ = write(&mut socket, Message::Close(None)).await;
        return;
    };
    drop(permit);
    let mut access = access;

    // Subscribe before acknowledging readiness so a snapshot and the stream overlap.
    if write(&mut socket, Message::Text("ready".into())).await {
        let (writer, mut reader) = socket.split();
        let (responses, replies) = mpsc::channel(1);
        let read = async {
            let mut rate = RateWindow::new(state.websocket.messages_per_second);
            let mut bytes = ByteRateWindow::new(state.websocket.bytes_per_second);
            while let Some(Ok(frame)) = reader.next().await {
                let frame = match frame {
                    Message::Binary(frame) => frame,
                    Message::Ping(_) | Message::Pong(_) => continue,
                    _ => return,
                };
                let size = frame.len() as u64;
                if !bytes.fits(size) {
                    return;
                }
                while !rate.allow() {
                    time::sleep(rate.retry_after()).await;
                }
                while !bytes.allow(size) {
                    time::sleep(bytes.retry_after()).await;
                }
                let Some(response) = respond(&state.relay, id, &mut access, frame).await else {
                    return;
                };
                if responses.send(response).await.is_err() {
                    return;
                }
            }
        };
        tokio::select! {
            _ = read => {},
            _ = send_frames(writer, live, replies) => {},
            _ = time::sleep(Duration::from_secs(expiry.saturating_sub(unix_seconds()))) => {},
        }
    }
    state.relay.unsubscribe(id).await;
}

async fn respond(
    relay: &RelayHandle,
    subscriber: SubscriberId,
    access: &mut SubscriptionAccess,
    frame: Bytes,
) -> Option<Message> {
    let frame_len = frame.len();
    let RelayFrame { request_id, body } = RelayFrame::decode(frame).ok()?;
    if request_id == 0 {
        return None;
    }
    let response = match body? {
        Body::Publish(envelope) => {
            let uid = envelope.transport_uid.clone();
            let ok = access.allows_outbound(&envelope)
                && relay
                    .accept_throttled(envelope, Some(subscriber))
                    .await
                    .is_ok();
            Body::Ack(Ack { uid, ok })
        }
        Body::Fetch(request) if frame_len <= 1024 + FRAME_OVERHEAD_LIMIT => {
            match relay.fetch_authorized(request, Some(access)).await {
                Ok(page) => Body::Page(page),
                Err(error) => {
                    log::warn!("WebSocket fetch failed subscriber={subscriber}: {error}");
                    Body::Error("history fetch failed".into())
                }
            }
        }
        Body::UpdateSubscription(request) if frame_len <= AUTH_LIMIT => {
            let group_claims = request.groups.join(",");
            let result = ClientFilter::parse(Some(&group_claims), None, None, unix_seconds())
                .map(|mut filter| {
                    filter
                        .device_signing_public_key
                        .clone_from(&access.device_signing_public_key);
                    filter
                });
            match result {
                Ok(filter) => {
                    let requested_group_count = filter.groups.len();
                    match relay.authorize(filter).await {
                        Ok(updated)
                            if updated.groups.len() == requested_group_count =>
                        {
                            match relay.update_subscription(subscriber, updated.clone()).await {
                                Ok(()) => {
                                    *access = updated;
                                    Body::SubscriptionAck(SubscriptionAck {
                                        ok: true,
                                        error: String::new(),
                                    })
                                }
                                Err(error) => Body::SubscriptionAck(SubscriptionAck {
                                    ok: false,
                                    error,
                                }),
                            }
                        }
                        Ok(_) => Body::SubscriptionAck(SubscriptionAck {
                            ok: false,
                            error: "one or more group claims were rejected".to_owned(),
                        }),
                        Err(error) => Body::SubscriptionAck(SubscriptionAck {
                            ok: false,
                            error,
                        }),
                    }
                }
                Err(error) => Body::SubscriptionAck(SubscriptionAck { ok: false, error }),
            }
        }
        Body::UpdateSubscription(_) => Body::SubscriptionAck(SubscriptionAck {
            ok: false,
            error: "group subscription update exceeds size limit".to_owned(),
        }),
        _ => return None,
    };
    Some(protobuf(request_id, response))
}

async fn send_frames(
    mut writer: impl Sink<Message> + Unpin,
    mut live: mpsc::Receiver<QueuedEnvelope>,
    mut replies: mpsc::Receiver<Message>,
) {
    let mut heartbeat = time::interval_at(
        time::Instant::now() + Duration::from_secs(25),
        Duration::from_secs(25),
    );
    loop {
        let message = tokio::select! {
            reply = replies.recv() => reply,
            live = live.recv() => live.map(|item| protobuf(0, Body::Live(item.take_envelope()))),
            _ = heartbeat.tick() => Some(Message::Ping(Bytes::new())),
        };
        let Some(message) = message else { return };
        if !write(&mut writer, message).await {
            return;
        }
    }
}

async fn write(socket: &mut (impl Sink<Message> + Unpin), message: Message) -> bool {
    matches!(
        time::timeout(Duration::from_secs(10), socket.send(message)).await,
        Ok(Ok(()))
    )
}

fn protobuf(request_id: u32, body: Body) -> Message {
    Message::Binary(
        RelayFrame {
            request_id,
            body: Some(body),
        }
        .encode_to_vec()
        .into(),
    )
}
