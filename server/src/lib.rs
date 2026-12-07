//! Felrax server services for HTTP, gRPC, message relay, and persistent storage.

mod config;
mod grpc;
mod http;
mod relay;
mod store;
mod subscriptions;
mod validation;

pub use config::ServerConfig;

use anyhow::Result;
use relay::Relay;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tonic::transport::Server;

pub async fn run(config: ServerConfig) -> Result<()> {
    let relay = Arc::new(Relay::open(&config)?);
    let retention_relay = relay.clone();
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(3600));
        loop {
            interval.tick().await;
            retention_relay.compact().await;
        }
    });
    log::info!("Felrax gRPC server starting on {}", config.grpc_bind);
    log::info!(
        "Felrax HTTP/WebSocket server starting on {}",
        config.http_bind
    );
    let grpc_service = grpc::service(
        relay.clone(),
        config.max_message_bytes,
        config.max_messages_per_connection_per_second,
        config.max_bytes_per_connection_per_second,
    );
    let grpc = Server::builder()
        .add_service(grpc_service)
        .serve(config.grpc_bind);
    let listener = tokio::net::TcpListener::bind(config.http_bind).await?;
    let http = axum::serve(listener, http::router(relay, config));
    tokio::select! {
        result = grpc => result?,
        result = http => result?,
        result = tokio::signal::ctrl_c() => result?,
    }
    Ok(())
}

pub(crate) fn unix_seconds() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |value| value.as_secs())
}
