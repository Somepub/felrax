use crate::felrax_message::felrax_bus_client::FelraxBusClient;
use crate::felrax_message::{self, Envelope};
use anyhow::Context;
use std::sync::Arc;
use tokio::sync::mpsc;
use tokio::time::{Duration, sleep};
use tokio_stream::wrappers::UnboundedReceiverStream;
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
        let addr = addr.to_string();
        let on_event = Arc::new(on_event);

        tokio::spawn({
            let on_event = on_event.clone();
            async move {
                let mut rx = rx;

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

                    let req_stream = UnboundedReceiverStream::new(&mut rx);

                    let resp = client.stream(tonic::Request::new(req_stream)).await;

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
