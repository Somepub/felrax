//! HTTP REST routes for the server.

use crate::{
    ServerConfig,
    relay::RelayHandle,
    subscriptions::{ClientFilter, SubscriptionAccess},
    unix_seconds,
};
use axum::{
    Json, Router,
    body::Bytes,
    extract::{DefaultBodyLimit, Query, State},
    http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode, header},
    response::IntoResponse,
    routing::{any, get, post},
};
use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
use felrax_network_engine::proto::message::{Envelope, FetchPage, FetchRequest};
use prost::Message as _;
use serde::{Deserialize, Serialize};
use std::{sync::Arc, time::Duration};
use tokio::sync::Semaphore;
use tower_http::cors::CorsLayer;

mod ws;

#[derive(Clone)]
struct RestState {
    relay: RelayHandle,
    request_permits: Arc<Semaphore>,
    websocket: ws::Config,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct FetchQuery {
    #[serde(default)]
    after_cursor: u64,
    #[serde(default)]
    before_cursor: u64,
    #[serde(default = "default_limit")]
    limit: u32,
    #[serde(default)]
    newest_first: bool,
    #[serde(default)]
    current_state_only: bool,
    #[serde(default)]
    exclude_retained_state_history: bool,
    #[serde(default)]
    retained_state_only: bool,
    #[serde(default)]
    exclude_state: bool,
    #[serde(default)]
    sender_scoped_state: bool,
    #[serde(default)]
    skip_message_count: bool,
    #[serde(default = "default_bytes")]
    max_bytes: u32,
    #[serde(default = "default_wait")]
    wait_ms: u64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Page {
    store_id: String,
    high_watermark: u64,
    message_count: u64,
    items: Vec<Item>,
    has_more: bool,
    current_state_only: bool,
}

#[derive(Serialize)]
struct Item {
    cursor: u64,
    bytes: String,
}

pub fn router(relay: RelayHandle, config: ServerConfig) -> Router {
    let allowed_origins = config
        .allowed_origins
        .iter()
        .filter_map(|origin| match origin.parse::<HeaderValue>() {
            Ok(origin) => Some(origin),
            Err(error) => {
                log::warn!("ignoring invalid CORS origin {origin:?}: {error}");
                None
            }
        })
        .collect::<Vec<_>>();
    let cors = CorsLayer::new()
        .allow_methods([Method::GET, Method::POST])
        .allow_headers([
            header::CONTENT_TYPE,
            HeaderName::from_static("x-felrax-groups"),
            HeaderName::from_static("x-felrax-device-key"),
            HeaderName::from_static("x-felrax-device-auth"),
        ]);
    let cors = if allowed_origins.is_empty() {
        cors
    } else {
        cors.allow_origin(allowed_origins.clone())
    };
    let request_limit = if config.max_connections == 0 {
        256
    } else {
        config.max_connections
    };
    let state = RestState {
        relay,
        request_permits: Arc::new(Semaphore::new(request_limit)),
        websocket: ws::Config::new(&config, allowed_origins),
    };
    Router::new()
        .route("/health", get(health))
        .route("/v1/envelopes", post(send).get(fetch))
        .route("/v1/live", get(live))
        .route("/v1/ws", any(ws::upgrade))
        .layer(DefaultBodyLimit::max(config.max_message_bytes))
        .layer(cors)
        .with_state(state)
}

async fn health() -> &'static str {
    "ok"
}

async fn send(
    State(state): State<RestState>,
    headers: HeaderMap,
    bytes: Bytes,
) -> Result<impl IntoResponse, (StatusCode, String)> {
    let _permit = request_permit(&state)?;
    let envelope =
        Envelope::decode(bytes).map_err(|error| (StatusCode::BAD_REQUEST, error.to_string()))?;
    let access = subscription_access(&state, &headers).await?;
    if !access.allows_outbound(&envelope) {
        return Err((
            StatusCode::FORBIDDEN,
            "device is not subscribed to this group".to_owned(),
        ));
    }
    let uid = BASE64.encode(&envelope.transport_uid);
    let inserted = state.relay.accept(envelope, None).await.map_err(|error| {
        let status = if error.contains("rate limit exceeded") {
            StatusCode::TOO_MANY_REQUESTS
        } else {
            StatusCode::BAD_REQUEST
        };
        (status, error)
    })?;
    Ok((
        StatusCode::ACCEPTED,
        Json(serde_json::json!({"accepted": true, "stored": inserted, "transportUid": uid})),
    ))
}

async fn fetch(
    State(state): State<RestState>,
    headers: HeaderMap,
    Query(query): Query<FetchQuery>,
) -> Result<Json<Page>, (StatusCode, String)> {
    let _permit = request_permit(&state)?;
    let access = subscription_access(&state, &headers).await?;
    page(&state, &query, &access).await.map(Json)
}

async fn live(
    State(state): State<RestState>,
    headers: HeaderMap,
    Query(query): Query<FetchQuery>,
) -> Result<Json<Page>, (StatusCode, String)> {
    let _permit = request_permit(&state)?;
    let access = subscription_access(&state, &headers).await?;
    let first = page(&state, &query, &access).await?;
    if !first.items.is_empty() {
        return Ok(Json(first));
    }
    let _ = tokio::time::timeout(
        Duration::from_millis(query.wait_ms.clamp(100, 30_000)),
        state.relay.wait_for_message(),
    )
    .await;
    page(&state, &query, &access).await.map(Json)
}

fn request_permit(
    state: &RestState,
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

async fn page(
    state: &RestState,
    query: &FetchQuery,
    access: &SubscriptionAccess,
) -> Result<Page, (StatusCode, String)> {
    let page = state
        .relay
        .fetch_authorized(
            FetchRequest {
                after_cursor: query.after_cursor,
                before_cursor: query.before_cursor,
                limit: query.limit,
                newest_first: query.newest_first,
                current_state_only: query.current_state_only,
                exclude_retained_state_history: query.exclude_retained_state_history,
                retained_state_only: query.retained_state_only,
                exclude_state: query.exclude_state,
                sender_scoped_state: query.sender_scoped_state,
                skip_message_count: query.skip_message_count,
                max_bytes: query.max_bytes,
            },
            Some(access),
        )
        .await
        .map_err(|error| (StatusCode::INTERNAL_SERVER_ERROR, error))?;
    Ok(from_page(page))
}

async fn subscription_access(
    state: &RestState,
    headers: &HeaderMap,
) -> Result<SubscriptionAccess, (StatusCode, String)> {
    let header = |name: &str| headers.get(name).and_then(|value| value.to_str().ok());
    let filter = ClientFilter::parse(
        header("x-felrax-groups"),
        header("x-felrax-device-key"),
        header("x-felrax-device-auth"),
        unix_seconds(),
    )
    .map_err(|error| (StatusCode::UNAUTHORIZED, error))?;
    state
        .relay
        .authorize(filter)
        .await
        .map_err(|error| (StatusCode::INTERNAL_SERVER_ERROR, error))
}

fn from_page(page: FetchPage) -> Page {
    Page {
        store_id: page.store_id,
        high_watermark: page.high_watermark,
        message_count: page.message_count,
        has_more: page.has_more,
        current_state_only: page.current_state_only,
        items: page
            .items
            .into_iter()
            .filter_map(|item| {
                item.envelope.map(|envelope| Item {
                    cursor: item.cursor,
                    bytes: BASE64.encode(envelope.encode_to_vec()),
                })
            })
            .collect(),
    }
}

fn default_limit() -> u32 {
    1000
}
fn default_bytes() -> u32 {
    256 * 1024
}
fn default_wait() -> u64 {
    25_000
}
