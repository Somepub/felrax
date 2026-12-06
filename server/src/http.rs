//! HTTP routes for the WebSocket relay and health probe.

use crate::{ServerConfig, relay::RelayHandle};
use axum::{
    Router,
    extract::DefaultBodyLimit,
    http::{HeaderValue, StatusCode},
    routing::{any, get},
};
use std::sync::Arc;
use tokio::sync::Semaphore;

mod ws;

#[derive(Clone)]
struct HttpState {
    relay: RelayHandle,
    request_permits: Arc<Semaphore>,
    websocket: ws::Config,
}

pub fn router(relay: RelayHandle, config: ServerConfig) -> Router {
    let allowed_origins = config
        .allowed_origins
        .iter()
        .filter_map(|origin| match origin.parse::<HeaderValue>() {
            Ok(origin) => Some(origin),
            Err(error) => {
                log::warn!("ignoring invalid WebSocket origin {origin:?}: {error}");
                None
            }
        })
        .collect::<Vec<_>>();
    let request_limit = if config.max_connections == 0 {
        256
    } else {
        config.max_connections
    };
    let state = HttpState {
        relay,
        request_permits: Arc::new(Semaphore::new(request_limit)),
        websocket: ws::Config::new(&config, allowed_origins),
    };
    Router::new()
        .route("/health", get(health))
        .route("/v1/ws", any(ws::upgrade))
        .layer(DefaultBodyLimit::max(config.max_message_bytes))
        .with_state(state)
}

async fn health() -> &'static str {
    "ok"
}

pub(super) fn request_permit(
    state: &HttpState,
) -> Result<tokio::sync::OwnedSemaphorePermit, (StatusCode, String)> {
    state
        .request_permits
        .clone()
        .try_acquire_owned()
        .map_err(|_| {
            (
                StatusCode::TOO_MANY_REQUESTS,
                "too many concurrent relay requests".to_owned(),
            )
        })
}
