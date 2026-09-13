mod config;
mod grpc;
mod relay;
mod rest;
mod store;
mod subscriptions;
mod validation;

pub use config::ServerConfig;

use anyhow::Result;
use relay::Relay;
use std::sync::Arc;
use std::time::Duration;
use tonic::transport::Server;

pub async fn run(config: ServerConfig) -> Result<()> {
    let subscriptions = Arc::new(subscriptions::SubscriptionStore::open(&config.database)?);
    let relay = Arc::new(Relay::open(&config, subscriptions.clone())?);
    let retention_relay = relay.clone();
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(3600));
        loop {
            interval.tick().await;
            retention_relay.compact().await;
        }
    });
    if config.access_token.is_empty() {
        log::warn!("FELRAX_ACCESS_TOKEN is empty; relay authentication is disabled");
    }
    if config.require_subscriptions {
        log::info!("Felrax group subscription enforcement enabled");
    }
    log::info!("Felrax gRPC server starting on {}", config.grpc_bind);
    log::info!("Felrax REST server starting on {}", config.http_bind);
    let grpc_service = grpc::service(
        relay.clone(),
        config.access_token.clone(),
        config.max_message_bytes,
        config.max_messages_per_connection_per_second,
        config.require_subscriptions,
    );
    let grpc = Server::builder()
        .add_service(grpc_service)
        .serve(config.grpc_bind);
    let listener = tokio::net::TcpListener::bind(config.http_bind).await?;
    let rest = axum::serve(listener, rest::router(relay, config));
    tokio::select! {
        result = grpc => result?,
        result = rest => result?,
        result = tokio::signal::ctrl_c() => result?,
    }
    Ok(())
}
