use crate::felrax_message::Envelope;
use crate::felrax_message::FetchRequest;
use crate::felrax_message::felrax_bus_client::FelraxBusClient;
use crate::felrax_message::{command, envelope, event};

use anyhow::{Context, Result};
use log::{error, info, warn};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;
use tokio::time::sleep;
use tokio_stream::wrappers::UnboundedReceiverStream;
use tonic::transport::Channel;

const MAX_FETCHED_PLI_AGE_SECS: u64 = 60 * 60;

pub async fn fetch_messages(addr: &str, since_unix_ms: u64, limit: u32) -> Result<Vec<Envelope>> {
    let url = format!("http://{}", addr);
    let channel = Channel::from_shared(url)
        .context("invalid grpc url")?
        .connect()
        .await
        .context("failed to connect for fetch")?;
    let mut client = FelraxBusClient::new(channel);

    let req = tonic::Request::new(FetchRequest {
        since_unix_ms,
        limit,
    });

    let mut stream = client.fetch(req).await?.into_inner();
    let mut results = Vec::new();
    while let Some(env) = stream.message().await? {
        results.push(env);
    }
    let fetched_count = results.len();
    let results = build_map_snapshot(results);
    info!(
        "fetched {} historical messages; replaying {} current map objects",
        fetched_count,
        results.len()
    );
    Ok(results)
}

fn build_map_snapshot(messages: Vec<Envelope>) -> Vec<Envelope> {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let mut latest_pli = HashMap::<String, (u64, usize)>::new();
    let mut latest_feature = HashMap::<String, (usize, bool)>::new();
    let mut latest_encrypted = HashMap::<Vec<u8>, (usize, bool)>::new();

    for (index, env) in messages.iter().enumerate() {
        if let Some(envelope::Body::Encrypted(payload)) = env.body.as_ref() {
            if !payload.snapshot_key.is_empty()
                && (payload.expires_at == 0 || now <= payload.expires_at)
            {
                latest_encrypted.insert(
                    payload.snapshot_key.clone(),
                    (index, payload.snapshot_visible),
                );
            }
        } else if let Some((uid, ts)) = pli_identity(env)
            && now.saturating_sub(ts) <= MAX_FETCHED_PLI_AGE_SECS
        {
            let entry = latest_pli.entry(uid.to_owned()).or_insert((ts, index));
            if ts >= entry.0 {
                *entry = (ts, index);
            }
        } else if let Some((uid, visible)) = feature_mutation(env) {
            latest_feature.insert(uid.to_owned(), (index, visible));
        }
    }

    messages
        .into_iter()
        .enumerate()
        .filter_map(|(index, env)| {
            let keep = if let Some(envelope::Body::Encrypted(payload)) = env.body.as_ref() {
                if payload.snapshot_key.is_empty() {
                    true
                } else {
                    (payload.expires_at == 0 || now <= payload.expires_at)
                        && latest_encrypted.get(&payload.snapshot_key) == Some(&(index, true))
                }
            } else if let Some((uid, ts)) = pli_identity(&env) {
                now.saturating_sub(ts) <= MAX_FETCHED_PLI_AGE_SECS
                    && latest_pli.get(uid) == Some(&(ts, index))
            } else if let Some((uid, _)) = feature_mutation(&env) {
                latest_feature.get(uid) == Some(&(index, true))
            } else {
                false
            };
            keep.then_some(env)
        })
        .collect()
}

fn feature_mutation(env: &Envelope) -> Option<(&str, bool)> {
    match env.body.as_ref()? {
        envelope::Body::Command(command_body) => match command_body.cmd.as_ref()? {
            command::Cmd::AddFeature(add) => Some((&add.feature.as_ref()?.uid, true)),
            command::Cmd::UpdateFeature(update) => Some((&update.feature.as_ref()?.uid, true)),
            command::Cmd::RemoveFeature(remove) => Some((&remove.uid, false)),
            _ => None,
        },
        envelope::Body::Event(event_body) => match event_body.ev.as_ref()? {
            event::Ev::FeatureAdded(add) => Some((&add.feature.as_ref()?.uid, true)),
            event::Ev::FeatureUpdated(update) => Some((&update.feature.as_ref()?.uid, true)),
            event::Ev::FeatureRemoved(remove) => Some((&remove.uid, false)),
            _ => None,
        },
        _ => None,
    }
}

fn pli_identity(env: &Envelope) -> Option<(&str, u64)> {
    let pli = match env.body.as_ref()? {
        envelope::Body::Command(command_body) => match command_body.cmd.as_ref()? {
            command::Cmd::UpdatePli(update) => update.location.as_ref()?,
            _ => return None,
        },
        envelope::Body::Event(event_body) => match event_body.ev.as_ref()? {
            event::Ev::PliUpdated(update) => update.location.as_ref()?,
            _ => return None,
        },
        _ => return None,
    };
    Some((&pli.uid, pli.ts))
}

pub struct GrpcClient {
    tx: mpsc::UnboundedSender<Envelope>,
}

impl GrpcClient {
    pub async fn start<F, G>(addr: &str, on_event: F, on_connected: G) -> Result<Arc<Self>>
    where
        F: Fn(Envelope) + Send + Sync + 'static,
        G: Fn(u64) + Send + Sync + 'static,
    {
        let (tx, mut rx) = mpsc::unbounded_channel::<Envelope>();
        let on_event = Arc::new(on_event);
        let on_connected = Arc::new(on_connected);
        let addr = addr.to_owned();

        tokio::spawn({
            let on_event = on_event.clone();
            let on_connected = on_connected.clone();
            async move {
                let mut pending = None;
                let mut reconnect_delay = Duration::from_millis(250);
                let mut generation = 0_u64;

                loop {
                    let channel =
                        match Self::connect_with_retry(&addr, Duration::from_secs(10)).await {
                            Ok(channel) => channel,
                            Err(e) => {
                                error!(
                                    "grpc connection failed: {e:#}; retrying in {reconnect_delay:?}"
                                );
                                sleep(reconnect_delay).await;
                                reconnect_delay = (reconnect_delay * 2).min(Duration::from_secs(5));
                                continue;
                            }
                        };

                    let mut client = FelraxBusClient::new(channel);
                    let (stream_tx, stream_rx) = mpsc::unbounded_channel::<Envelope>();
                    let outbound = UnboundedReceiverStream::new(stream_rx);
                    let mut response = match client.stream(tonic::Request::new(outbound)).await {
                        Ok(response) => response.into_inner(),
                        Err(e) => {
                            error!("grpc stream setup failed: {e:#}");
                            sleep(reconnect_delay).await;
                            reconnect_delay = (reconnect_delay * 2).min(Duration::from_secs(5));
                            continue;
                        }
                    };

                    info!("grpc stream established");
                    generation = generation.saturating_add(1);
                    (on_connected)(generation);
                    reconnect_delay = Duration::from_millis(250);

                    if let Some(env) = pending.take()
                        && let Err(e) = stream_tx.send(env)
                    {
                        pending = Some(e.0);
                        continue;
                    }

                    loop {
                        tokio::select! {
                            outbound = rx.recv() => {
                                let Some(env) = outbound else {
                                    info!("grpc outbound channel closed");
                                    return;
                                };
                                if let Err(e) = stream_tx.send(env) {
                                    pending = Some(e.0);
                                    break;
                                }
                            }
                            inbound = response.message() => {
                                match inbound {
                                    Ok(Some(env)) => (on_event)(env),
                                    Ok(None) => {
                                        warn!("grpc stream ended by server; reconnecting");
                                        break;
                                    }
                                    Err(e) => {
                                        warn!("grpc stream receive failed: {e:#}; reconnecting");
                                        break;
                                    }
                                }
                            }
                        }
                    }

                    sleep(reconnect_delay).await;
                }
            }
        });

        Ok(Arc::new(Self { tx }))
    }

    async fn connect_with_retry(addr: &str, timeout: Duration) -> Result<Channel> {
        let url = format!("http://{}", addr);
        let start = std::time::Instant::now();
        let mut last_error = None;

        while start.elapsed() < timeout {
            match Channel::from_shared(url.clone())
                .context("invalid grpc url")?
                .connect()
                .await
            {
                Ok(channel) => {
                    return Ok(channel);
                }
                Err(e) => {
                    last_error = Some(e);
                    sleep(Duration::from_millis(500)).await;
                }
            }
        }

        Err(last_error
            .map(|e| anyhow::anyhow!("grpc connection timeout: {:#}", e))
            .unwrap_or_else(|| anyhow::anyhow!("grpc connection timeout")))
    }

    pub fn send(&self, env: Envelope) {
        let _ = self.tx.send(env);
    }
}
