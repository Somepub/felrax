//! GRPC service routes for the server.

use crate::{
    relay::RelayHandle,
    subscriptions::{ClientFilter, SubscriptionAccess},
    unix_seconds, validation,
};
use felrax_network_engine::proto::message::{
    Ack, Envelope, FetchPage, FetchRequest,
    felrax_bus_server::{FelraxBus, FelraxBusServer},
};
use futures::Stream;
use prost::Message as _;
use std::pin::Pin;
use tokio::time::sleep;
use tokio_stream::{StreamExt, wrappers::ReceiverStream};
use tonic::{Request, Response, Status, Streaming};

type ResponseStream = Pin<Box<dyn Stream<Item = Result<Envelope, Status>> + Send>>;

pub(crate) struct Service {
    relay: RelayHandle,
    max_messages_per_connection_per_second: u32,
    max_bytes_per_connection_per_second: u64,
}

pub fn service(
    relay: RelayHandle,
    max_message_bytes: usize,
    max_messages_per_connection_per_second: u32,
    max_bytes_per_connection_per_second: u64,
) -> FelraxBusServer<Service> {
    FelraxBusServer::new(Service {
        relay,
        max_messages_per_connection_per_second,
        max_bytes_per_connection_per_second,
    })
    .max_decoding_message_size(max_message_bytes)
    .max_encoding_message_size(max_message_bytes)
}

impl Service {
    async fn subscription_access<T>(
        &self,
        request: &Request<T>,
    ) -> Result<SubscriptionAccess, Status> {
        let header = |name: &str| {
            request
                .metadata()
                .get(name)
                .and_then(|value| value.to_str().ok())
        };
        let filter = ClientFilter::parse(
            header("x-felrax-groups"),
            header("x-felrax-device-key"),
            header("x-felrax-device-auth"),
            unix_seconds(),
        )
        .map_err(Status::unauthenticated)?;
        self.relay.authorize(filter).await.map_err(Status::internal)
    }
}

#[tonic::async_trait]
impl FelraxBus for Service {
    type StreamStream = ResponseStream;

    async fn stream(
        &self,
        request: Request<Streaming<Envelope>>,
    ) -> Result<Response<Self::StreamStream>, Status> {
        let access = self.subscription_access(&request).await?;
        let mut inbound = request.into_inner();
        let (subscriber_id, rx) = self
            .relay
            .subscribe(Some(access.clone()))
            .await
            .map_err(Status::resource_exhausted)?;
        let relay = self.relay.clone();
        let max_messages = self.max_messages_per_connection_per_second;
        let max_bytes = self.max_bytes_per_connection_per_second;
        tokio::spawn(async move {
            let mut rate_window = validation::RateWindow::new(max_messages);
            let mut byte_window = validation::ByteRateWindow::new(max_bytes);
            while let Ok(Some(envelope)) = inbound.message().await {
                let envelope_bytes = envelope.encoded_len() as u64;
                if !byte_window.fits(envelope_bytes) {
                    log::warn!("Felrax stream rate limit exceeded subscriber={subscriber_id}");
                    break;
                }
                while !rate_window.allow() {
                    sleep(rate_window.retry_after()).await;
                }
                while !byte_window.allow(envelope_bytes) {
                    sleep(byte_window.retry_after()).await;
                }
                if !access.allows_outbound(&envelope) {
                    log::warn!(
                        "Felrax stream rejected unauthorized group subscriber={subscriber_id}"
                    );
                    continue;
                }
                if let Err(error) = relay.accept_throttled(envelope, Some(subscriber_id)).await {
                    log::warn!(
                        "Felrax stream rejected envelope subscriber={subscriber_id}: {error}"
                    );
                }
            }
            relay.unsubscribe(subscriber_id).await;
        });
        Ok(Response::new(Box::pin(
            ReceiverStream::new(rx).map(|queued| Ok(queued.take_envelope())),
        )))
    }

    async fn send(&self, request: Request<Envelope>) -> Result<Response<Ack>, Status> {
        let access = self.subscription_access(&request).await?;
        let envelope = request.into_inner();
        if !access.allows_outbound(&envelope) {
            return Err(Status::permission_denied(
                "device is not subscribed to this group",
            ));
        }
        let uid = envelope.transport_uid.clone();
        self.relay
            .accept(envelope, None)
            .await
            .map_err(Status::invalid_argument)?;
        Ok(Response::new(Ack { uid, ok: true }))
    }

    async fn fetch(&self, request: Request<FetchRequest>) -> Result<Response<FetchPage>, Status> {
        let access = self.subscription_access(&request).await?;
        let request = request.into_inner();
        self.relay
            .fetch_authorized(request, Some(&access))
            .await
            .map(Response::new)
            .map_err(Status::internal)
    }
}
