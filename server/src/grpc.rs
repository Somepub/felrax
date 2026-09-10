use crate::{relay::RelayHandle, validation};
use felrax_network_engine::proto::message::{
    Ack, Envelope, FetchPage, FetchRequest,
    felrax_bus_server::{FelraxBus, FelraxBusServer},
};
use futures::Stream;
use std::pin::Pin;
use tokio_stream::{StreamExt, wrappers::ReceiverStream};
use tonic::{Request, Response, Status, Streaming};

type ResponseStream = Pin<Box<dyn Stream<Item = Result<Envelope, Status>> + Send>>;

pub(crate) struct Service {
    relay: RelayHandle,
    token: String,
    max_messages_per_connection_per_second: u32,
}

pub fn service(
    relay: RelayHandle,
    token: String,
    max_message_bytes: usize,
    max_messages_per_connection_per_second: u32,
) -> FelraxBusServer<Service> {
    FelraxBusServer::new(Service {
        relay,
        token,
        max_messages_per_connection_per_second,
    })
    .max_decoding_message_size(max_message_bytes)
    .max_encoding_message_size(max_message_bytes)
}

impl Service {
    fn authorize<T>(&self, request: &Request<T>) -> Result<(), Status> {
        let authorization = request
            .metadata()
            .get("authorization")
            .and_then(|value| value.to_str().ok());
        validation::authorized(&self.token, authorization)
            .then_some(())
            .ok_or_else(|| Status::unauthenticated("invalid access token"))
    }
}

#[tonic::async_trait]
impl FelraxBus for Service {
    type StreamStream = ResponseStream;

    async fn stream(
        &self,
        request: Request<Streaming<Envelope>>,
    ) -> Result<Response<Self::StreamStream>, Status> {
        self.authorize(&request)?;
        let mut inbound = request.into_inner();
        let (subscriber_id, rx) = self
            .relay
            .subscribe()
            .await
            .map_err(Status::resource_exhausted)?;
        let relay = self.relay.clone();
        let max_messages = self.max_messages_per_connection_per_second;
        tokio::spawn(async move {
            let mut rate_window = validation::RateWindow::new(max_messages);
            while let Ok(Some(envelope)) = inbound.message().await {
                if !rate_window.allow() {
                    log::warn!("Felrax stream rate limit exceeded subscriber={subscriber_id}");
                    break;
                }
                if let Err(error) = relay.accept(envelope, Some(subscriber_id)).await {
                    log::warn!(
                        "Felrax stream rejected envelope subscriber={subscriber_id}: {error}"
                    );
                    if error == "rate limit exceeded" {
                        break;
                    }
                }
            }
            relay.unsubscribe(subscriber_id).await;
        });
        Ok(Response::new(Box::pin(ReceiverStream::new(rx).map(Ok))))
    }

    async fn send(&self, request: Request<Envelope>) -> Result<Response<Ack>, Status> {
        self.authorize(&request)?;
        let envelope = request.into_inner();
        let uid = envelope.transport_uid.clone();
        self.relay
            .accept(envelope, None)
            .await
            .map_err(Status::invalid_argument)?;
        Ok(Response::new(Ack { uid, ok: true }))
    }

    async fn fetch(&self, request: Request<FetchRequest>) -> Result<Response<FetchPage>, Status> {
        self.authorize(&request)?;
        self.relay
            .fetch(request.into_inner())
            .await
            .map(Response::new)
            .map_err(Status::internal)
    }
}
