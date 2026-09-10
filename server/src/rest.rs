use crate::{ServerConfig, relay::RelayHandle, validation};
use axum::{
    Json, Router,
    body::Bytes,
    extract::{DefaultBodyLimit, Query, State},
    http::{HeaderMap, StatusCode},
    response::IntoResponse,
    routing::{get, post},
};
use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
use felrax_network_engine::proto::message::{Envelope, FetchPage, FetchRequest};
use prost::Message as _;
use serde::{Deserialize, Serialize};
use std::time::Duration;
use tower_http::cors::CorsLayer;

#[derive(Clone)]
struct RestState {
    relay: RelayHandle,
    token: String,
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
    items: Vec<Item>,
    has_more: bool,
}

#[derive(Serialize)]
struct Item {
    cursor: u64,
    bytes: String,
}

pub fn router(relay: RelayHandle, config: ServerConfig) -> Router {
    let state = RestState {
        relay,
        token: config.access_token,
    };
    Router::new()
        .route("/health", get(health))
        .route("/v1/envelopes", post(send).get(fetch))
        .route("/v1/live", get(live))
        .layer(DefaultBodyLimit::max(config.max_message_bytes))
        .layer(CorsLayer::permissive())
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
    authenticate(&state, &headers)?;
    let envelope =
        Envelope::decode(bytes).map_err(|error| (StatusCode::BAD_REQUEST, error.to_string()))?;
    let uid = BASE64.encode(&envelope.transport_uid);
    let inserted = state.relay.accept(envelope, None).await.map_err(|error| {
        let status = if error == "rate limit exceeded" {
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
    authenticate(&state, &headers)?;
    page(&state, &query).await.map(Json)
}

async fn live(
    State(state): State<RestState>,
    headers: HeaderMap,
    Query(query): Query<FetchQuery>,
) -> Result<Json<Page>, (StatusCode, String)> {
    authenticate(&state, &headers)?;
    let first = page(&state, &query).await?;
    if !first.items.is_empty() || first.high_watermark > query.after_cursor {
        return Ok(Json(first));
    }
    let _ = tokio::time::timeout(
        Duration::from_millis(query.wait_ms.clamp(100, 30_000)),
        state.relay.wait_for_message(),
    )
    .await;
    page(&state, &query).await.map(Json)
}

async fn page(state: &RestState, query: &FetchQuery) -> Result<Page, (StatusCode, String)> {
    let value = state
        .relay
        .fetch(FetchRequest {
            after_cursor: query.after_cursor,
            before_cursor: query.before_cursor,
            limit: query.limit,
            newest_first: query.newest_first,
            max_bytes: query.max_bytes,
        })
        .await
        .map_err(|error| (StatusCode::INTERNAL_SERVER_ERROR, error))?;
    Ok(from_page(value))
}

fn authenticate(state: &RestState, headers: &HeaderMap) -> Result<(), (StatusCode, String)> {
    let authorization = headers
        .get("authorization")
        .and_then(|value| value.to_str().ok());
    validation::authorized(&state.token, authorization)
        .then_some(())
        .ok_or((StatusCode::UNAUTHORIZED, "invalid access token".to_owned()))
}

fn from_page(page: FetchPage) -> Page {
    Page {
        store_id: page.store_id,
        high_watermark: page.high_watermark,
        has_more: page.has_more,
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
