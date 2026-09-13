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
    let mut after_cursor = query.after_cursor;
    let mut before_cursor = query.before_cursor;
    let mut output = Page {
        store_id: String::new(),
        high_watermark: 0,
        message_count: 0,
        items: Vec::new(),
        has_more: false,
    };
    let mut completed = false;
    for _ in 0..32 {
        let value = state
            .relay
            .fetch(FetchRequest {
                after_cursor,
                before_cursor,
                limit: 5000,
                newest_first: query.newest_first,
                max_bytes: query.max_bytes,
            })
            .await
            .map_err(|error| (StatusCode::INTERNAL_SERVER_ERROR, error))?;
        output.store_id = value.store_id.clone();
        output.high_watermark = value.high_watermark;
        output.message_count = value.message_count;
        let mut last_cursor = None;
        for item in &value.items {
            last_cursor = Some(item.cursor);
            if output.items.len() >= query.limit as usize {
                output.has_more = true;
                break;
            }
            let Some(envelope) = item.envelope.as_ref() else {
                continue;
            };
            if !access.allows(envelope) {
                continue;
            }
            let bytes = envelope.encode_to_vec();
            let used = output
                .items
                .iter()
                .map(|item: &Item| BASE64.decode(&item.bytes).map_or(0, |value| value.len()))
                .sum::<usize>();
            if !output.items.is_empty()
                && used.saturating_add(bytes.len()) > query.max_bytes as usize
            {
                output.has_more = true;
                break;
            }
            output.items.push(Item {
                cursor: item.cursor,
                bytes: BASE64.encode(bytes),
            });
        }
        if output.items.len() >= query.limit as usize || !value.has_more || last_cursor.is_none() {
            output.has_more |=
                value.has_more && last_cursor.is_some_and(|cursor| cursor != query.after_cursor);
            completed = true;
            break;
        }
        if query.newest_first {
            if let Some(last_cursor) = last_cursor {
                before_cursor = last_cursor;
            }
        } else {
            if let Some(last_cursor) = last_cursor {
                after_cursor = last_cursor;
            }
        }
    }
    if !completed {
        output.has_more = true;
    }
    Ok(output)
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
