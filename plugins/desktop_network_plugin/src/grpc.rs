use crate::felrax_message::Envelope;
use crate::felrax_message::felrax_bus_client::FelraxBusClient;

use anyhow::Context;
use async_stream::stream;
use log::{debug, error};
use std::sync::Arc;
use tokio::sync::mpsc;
use tonic::transport::Channel;

pub struct GrpcClient {
    tx: mpsc::UnboundedSender<Envelope>,
}

impl GrpcClient {
    pub async fn start<F>(addr: &str, on_event: F) -> anyhow::Result<Arc<Self>>
    where
        F: Fn(Envelope) + Send + Sync + 'static,
    {
        let (tx, mut rx) = mpsc::unbounded_channel::<Envelope>();
        let on_event = Arc::new(on_event);

        let channel = Channel::from_shared(format!("http://{}", addr))
            .context("bad grpc url")?
            .connect()
            .await?;

        let mut client = FelraxBusClient::new(channel);

        tokio::spawn({
            let on_event = on_event.clone();
            async move {
                let outbound = stream! {
                    while let Some(env) = rx.recv().await {
                        //debug!("grpc send");
                        yield env;
                    }
                };

                match client.stream(tonic::Request::new(outbound)).await {
                    Ok(mut resp) => {
                        while let Ok(Some(env)) = resp.get_mut().message().await {
                            //debug!("grpc recv");
                            (on_event)(env);
                        }
                    }
                    Err(e) => {
                        error!("grpc stream failed: {:#}", e);
                    }
                }
            }
        });

        Ok(Arc::new(Self { tx }))
    }

    pub fn send(&self, env: Envelope) {
        let _ = self.tx.send(env);
    }
}
