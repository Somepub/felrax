use crate::{relay::RelayHandle, subscriptions::SubscriptionAccess, validation};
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
    require_subscriptions: bool,
}

pub fn service(
    relay: RelayHandle,
    token: String,
    max_message_bytes: usize,
    max_messages_per_connection_per_second: u32,
    require_subscriptions: bool,
) -> FelraxBusServer<Service> {
    FelraxBusServer::new(Service {
        relay,
        token,
        max_messages_per_connection_per_second,
        require_subscriptions,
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

    fn subscription_access<T>(
        &self,
        request: &Request<T>,
    ) -> Result<Option<SubscriptionAccess>, Status> {
        let token = request
            .metadata()
            .get("x-felrax-subscription")
            .and_then(|value| value.to_str().ok());
        let Some(token) = token else {
            return if self.require_subscriptions {
                Ok(Some(SubscriptionAccess::default()))
            } else {
                Ok(None)
            };
        };
        self.relay
            .subscription_access(token)
            .map_err(Status::internal)?
            .ok_or_else(|| Status::permission_denied("invalid or expired group subscription"))
            .map(Some)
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
        let access = self.subscription_access(&request)?;
        let mut inbound = request.into_inner();
        let (subscriber_id, rx) = self
            .relay
            .subscribe(access)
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
        let access = self.subscription_access(&request)?;
        let envelope = request.into_inner();
        if let Some(access) = access.as_ref()
            && !access.allows_outbound(&envelope)
        {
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
        self.authorize(&request)?;
        let access = self.subscription_access(&request)?;
        let request = request.into_inner();
        self.relay
            .fetch_authorized(request, access.as_ref())
            .await
            .map(Response::new)
            .map_err(Status::internal)
    }
}
