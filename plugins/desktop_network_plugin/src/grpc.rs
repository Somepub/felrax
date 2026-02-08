use crate::felrax_message::Envelope;
use crate::felrax_message::felrax_bus_client::FelraxBusClient;

use anyhow::Context;
use async_stream::stream;
use std::sync::Arc;
use tokio::sync::{Mutex, mpsc};
use tokio::time::{Duration, sleep};
use tonic::transport::Channel;

pub struct GrpcClient {
    tx: mpsc::UnboundedSender<Envelope>,
}

impl GrpcClient {
    pub async fn start<F>(addr: &str, on_event: F) -> anyhow::Result<Arc<Self>>
    where
        F: Fn(Envelope) + Send + Sync + 'static,
    {
        let (tx, rx) = mpsc::unbounded_channel::<Envelope>();
        let rx = Arc::new(Mutex::new(rx));

        let addr = addr.to_string();
        let on_event = Arc::new(on_event);

        tokio::spawn({
            let rx = rx.clone();
            let on_event = on_event.clone();
            async move {
                loop {
                    let channel = match Channel::from_shared(format!("http://{}", addr))
                        .context("bad grpc url")
                    {
                        Ok(c) => match c.connect().await {
                            Ok(ch) => ch,
                            Err(_) => {
                                sleep(Duration::from_secs(1)).await;
                                continue;
                            }
                        },
                        Err(_) => {
                            sleep(Duration::from_secs(1)).await;
                            continue;
                        }
                    };

                    let mut client = FelraxBusClient::new(channel);

                    let outbound = {
                        let rx = rx.clone();
                        stream! {
                            loop {
                                let next = { rx.lock().await.recv().await };
                                match next {
                                    Some(env) => yield env,
                                    None => break,
                                }
                            }
                        }
                    };

                    let resp = client.stream(tonic::Request::new(outbound)).await;

                    if let Ok(mut resp) = resp {
                        let mut inbound = resp.into_inner();
                        while let Ok(Some(env)) = inbound.message().await {
                            (on_event)(env);
                        }
                    }

                    sleep(Duration::from_secs(1)).await;
                }
            }
        });

        Ok(Arc::new(Self { tx }))
    }

    pub fn send(&self, env: Envelope) {
        let _ = self.tx.send(env);
    }
}
