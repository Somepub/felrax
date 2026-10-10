use crate::{ServerConfig, relay::RelayHandle, subscriptions::SubscriptionAccess, validation};
use axum::{
    Json, Router,
    body::Bytes,
    extract::{DefaultBodyLimit, Query, State},
    http::{HeaderMap, StatusCode},
    response::IntoResponse,
    routing::{get, post},
};
use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
use felrax_network_engine::proto::message::{
    Envelope, FetchPage, FetchRequest, GroupMembershipGrant,
};
use prost::Message as _;
use serde::{Deserialize, Serialize};
use std::time::Duration;
use tower_http::cors::CorsLayer;

#[derive(Clone)]
struct RestState {
    relay: RelayHandle,
    token: String,
    require_subscriptions: bool,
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
    let state = RestState {
        relay,
        token: config.access_token,
        require_subscriptions: config.require_subscriptions,
    };
    Router::new()
        .route("/health", get(health))
        .route("/v1/envelopes", post(send).get(fetch))
        .route("/v1/live", get(live))
        .route("/v1/subscriptions", post(issue_subscription))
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
    let access = subscription_access(&state, &headers)?;
    if let Some(access) = access.as_ref()
        && !access.allows_outbound(&envelope)
    {
        return Err((
            StatusCode::FORBIDDEN,
            "device is not subscribed to this group".to_owned(),
        ));
    }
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
    let access = subscription_access(&state, &headers)?;
    page(&state, &query, access.as_ref()).await.map(Json)
}

async fn live(
    State(state): State<RestState>,
    headers: HeaderMap,
    Query(query): Query<FetchQuery>,
) -> Result<Json<Page>, (StatusCode, String)> {
    authenticate(&state, &headers)?;
    let access = subscription_access(&state, &headers)?;
    let first = page(&state, &query, access.as_ref()).await?;
    if !first.items.is_empty() || first.high_watermark > query.after_cursor {
        return Ok(Json(first));
    }
    let _ = tokio::time::timeout(
        Duration::from_millis(query.wait_ms.clamp(100, 30_000)),
        state.relay.wait_for_message(),
    )
    .await;
    page(&state, &query, access.as_ref()).await.map(Json)
}

async fn page(
    state: &RestState,
    query: &FetchQuery,
    access: Option<&SubscriptionAccess>,
) -> Result<Page, (StatusCode, String)> {
    let Some(access) = access else {
        return page_unfiltered(state, query).await;
    };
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
                max_bytes: query.max_bytes,
            },
            Some(access),
        )
        .await
        .map_err(|error| (StatusCode::INTERNAL_SERVER_ERROR, error))?;
    Ok(from_page(page))
}

async fn page_unfiltered(
    state: &RestState,
    query: &FetchQuery,
) -> Result<Page, (StatusCode, String)> {
    let value = state
        .relay
        .fetch(FetchRequest {
            after_cursor: query.after_cursor,
            before_cursor: query.before_cursor,
            limit: query.limit,
            newest_first: query.newest_first,
            current_state_only: query.current_state_only,
            exclude_retained_state_history: query.exclude_retained_state_history,
            retained_state_only: query.retained_state_only,
            max_bytes: query.max_bytes,
        })
        .await
        .map_err(|error| (StatusCode::INTERNAL_SERVER_ERROR, error))?;
    Ok(from_page(value))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SubscriptionRequest {
    group_id: String,
    device_id: String,
    owner_signing_public_key: String,
    issued_at: u64,
    expires_at: u64,
    signature: String,
    device_signing_public_key: String,
    device_signature: String,
}

async fn issue_subscription(
    State(state): State<RestState>,
    headers: HeaderMap,
    Json(request): Json<SubscriptionRequest>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    authenticate(&state, &headers)?;
    let decode = |value: &str| {
        BASE64
            .decode(value)
            .map_err(|error| (StatusCode::BAD_REQUEST, error.to_string()))
    };
    let grant = GroupMembershipGrant {
        group_id: decode(&request.group_id)?,
        device_id: request.device_id,
        owner_signing_public_key: decode(&request.owner_signing_public_key)?,
        issued_at: request.issued_at,
        expires_at: request.expires_at,
        signature: decode(&request.signature)?,
        device_signing_public_key: decode(&request.device_signing_public_key)?,
        device_signature: decode(&request.device_signature)?,
    };
    let (token, expires_at) = state
        .relay
        .issue_subscription(&grant)
        .map_err(|error| (StatusCode::BAD_REQUEST, error.to_string()))?;
    Ok(Json(
        serde_json::json!({"token": token, "groupId": request.group_id, "deviceId": grant.device_id, "expiresAt": expires_at}),
    ))
}

fn authenticate(state: &RestState, headers: &HeaderMap) -> Result<(), (StatusCode, String)> {
    let authorization = headers
        .get("authorization")
        .and_then(|value| value.to_str().ok());
    validation::authorized(&state.token, authorization)
        .then_some(())
        .ok_or((StatusCode::UNAUTHORIZED, "invalid access token".to_owned()))
}

fn subscription_access(
    state: &RestState,
    headers: &HeaderMap,
) -> Result<Option<SubscriptionAccess>, (StatusCode, String)> {
    let token = headers
        .get("x-felrax-subscription")
        .and_then(|value| value.to_str().ok());
    let Some(token) = token else {
        return if state.require_subscriptions {
            Ok(Some(SubscriptionAccess::default()))
        } else {
            Ok(None)
        };
    };
    state
        .relay
        .subscription_access(token)
        .map_err(|error| (StatusCode::INTERNAL_SERVER_ERROR, error))?
        .ok_or((
            StatusCode::FORBIDDEN,
            "invalid or expired group subscription".to_owned(),
        ))
        .map(Some)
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
