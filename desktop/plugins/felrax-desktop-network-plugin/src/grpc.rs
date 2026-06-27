use crate::felrax_message::Envelope;
use crate::felrax_message::FetchRequest;
use crate::felrax_message::felrax_bus_client::FelraxBusClient;

use anyhow::{Context, Result};
use async_stream::stream;
use log::{error, info, warn};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;
use tokio::time::sleep;
use tonic::transport::Channel;

pub async fn fetch_messages(
    addr: &str,
    types: Vec<String>,
    since_unix_ms: u64,
    limit: u32,
) -> Result<Vec<Envelope>> {
    let url = format!("http://{}", addr);
    let channel = Channel::from_shared(url)
        .context("invalid grpc url")?
        .connect()
        .await
        .context("failed to connect for fetch")?;
    let mut client = FelraxBusClient::new(channel);

    let req = tonic::Request::new(FetchRequest {
        message_types: types,
        since_unix_ms,
        limit,
    });

    let mut stream = client.fetch(req).await?.into_inner();
    let mut results = Vec::new();
    while let Some(env) = stream.message().await? {
        results.push(env);
    }
    info!("fetched {} historical messages", results.len());
    Ok(results)
}

pub struct GrpcClient {
    tx: mpsc::UnboundedSender<Envelope>,
}

impl GrpcClient {
    pub async fn start<F>(addr: &str, on_event: F) -> Result<Arc<Self>>
    where
        F: Fn(Envelope) + Send + Sync + 'static,
    {
        let (tx, mut rx) = mpsc::unbounded_channel::<Envelope>();
        let on_event = Arc::new(on_event);

        let channel = Self::connect_with_retry(addr, Duration::from_secs(10)).await?;
        let mut client = FelraxBusClient::new(channel);

        tokio::spawn({
            let on_event = on_event.clone();
            async move {
                let outbound = stream! {
                    while let Some(env) = rx.recv().await {
                        yield env;
                    }
                };

                match client.stream(tonic::Request::new(outbound)).await {
                    Ok(mut resp) => {
                        info!("grpc stream established");
                        while let Ok(Some(env)) = resp.get_mut().message().await {
                            (on_event)(env);
                        }
                        warn!("grpc stream ended");
                    }
                    Err(e) => {
                        error!("grpc stream failed: {:#}", e);
                    }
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
