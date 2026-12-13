use super::{FETCH_MAX_BYTES, FETCH_PAGE_SIZE, FetchAdapter, TransportClient};
use crate::proto::message::{Ack, Envelope, FetchPage, FetchRequest, StoredEnvelope};
use crate::transport::TransportCapabilities;
use anyhow::{Result, anyhow};
use js_sys::{Array, Function, Object, Promise, Reflect, Uint8Array};
use prost::Message as _;
use std::sync::Arc;
use wasm_bindgen::{JsCast, JsValue};
impl TransportClient {
    pub const fn capabilities() -> TransportCapabilities {
        TransportCapabilities::history_stream()
    }

    pub fn start(transport: &JsValue) -> Result<Arc<Self>> {
        Ok(Arc::new(Self {
            fetch: match get_function(transport, "fetchProtobuf") {
                Ok(fetch) => FetchAdapter::Protobuf(fetch),
                Err(_) => FetchAdapter::Object(get_function(transport, "fetch")?),
            },
            send_fn: get_function(transport, "send")?,
        }))
    }

    pub async fn send(&self, envelope: &Envelope) -> Result<Option<Ack>> {
        call_send(&self.send_fn, envelope).await
    }

    #[allow(clippy::result_large_err)]
    pub fn try_send(&self, envelope: Envelope) -> Result<(), Envelope> {
        let send_fn = self.send_fn.clone();
        wasm_bindgen_futures::spawn_local(async move {
            match call_send(&send_fn, &envelope).await {
                Ok(Some(ack)) if !ack.ok => log::warn!("relay rejected outbound envelope"),
                Err(error) => log::warn!("outbound send failed: {error:#}"),
                _ => {}
            }
        });
        Ok(())
    }

    pub(super) async fn fetch_request(&self, request: FetchRequest) -> Result<FetchPage> {
        match &self.fetch {
            FetchAdapter::Protobuf(fetch) => {
                let bytes = Uint8Array::from(request.encode_to_vec().as_slice());
                let page = invoke(fetch, &bytes).await?;
                let page = page
                    .dyn_into::<Uint8Array>()
                    .map_err(|_| anyhow!("expected a protobuf FetchPage byte array"))?;
                Ok(FetchPage::decode(page.to_vec().as_slice())?)
            }
            FetchAdapter::Object(fetch) => fetch_object(fetch, request).await,
        }
    }

    pub(super) async fn fetch_page(
        &self,
        after_cursor: u64,
        before_cursor: u64,
        newest_first: bool,
        skip_message_count: bool,
    ) -> Result<FetchPage> {
        self.fetch_request(FetchRequest {
            after_cursor,
            before_cursor,
            newest_first,
            skip_message_count,
            exclude_retained_state_history: true,
            ..page_defaults()
        })
        .await
    }

    pub(super) async fn fetch_plain_page(
        &self,
        after_cursor: u64,
        before_cursor: u64,
        skip_message_count: bool,
    ) -> Result<FetchPage> {
        self.fetch_request(FetchRequest {
            after_cursor,
            before_cursor,
            skip_message_count,
            exclude_retained_state_history: true,
            exclude_state: true,
            ..page_defaults()
        })
        .await
    }

    pub(super) async fn fetch_all_page(
        &self,
        after_cursor: u64,
        before_cursor: u64,
        skip_message_count: bool,
    ) -> Result<FetchPage> {
        self.fetch_request(FetchRequest {
            after_cursor,
            before_cursor,
            skip_message_count,
            ..page_defaults()
        })
        .await
    }

    pub(super) async fn fetch_state_page(&self, before_cursor: u64) -> Result<FetchPage> {
        self.fetch_request(FetchRequest {
            before_cursor,
            newest_first: true,
            current_state_only: true,
            sender_scoped_state: true,
            ..page_defaults()
        })
        .await
    }

    pub fn stop(&self) {}
}

fn page_defaults() -> FetchRequest {
    FetchRequest {
        limit: FETCH_PAGE_SIZE,
        max_bytes: FETCH_MAX_BYTES,
        ..FetchRequest::default()
    }
}

fn get_function(transport: &JsValue, name: &str) -> Result<Function> {
    let value = Reflect::get(transport, &JsValue::from_str(name))
        .map_err(|error| anyhow!("transport.{name} missing: {error:?}"))?;
    value
        .dyn_into::<Function>()
        .map_err(|_| anyhow!("transport.{name} is not a function"))
}

async fn await_maybe_promise(value: JsValue) -> Result<JsValue> {
    if value.is_instance_of::<Promise>() {
        let promise: Promise = value.unchecked_into();
        wasm_bindgen_futures::JsFuture::from(promise)
            .await
            .map_err(|error| anyhow!("promise rejected: {error:?}"))
    } else {
        Ok(value)
    }
}

async fn invoke(function: &Function, argument: &JsValue) -> Result<JsValue> {
    let result = function
        .call1(&JsValue::NULL, argument)
        .map_err(|error| anyhow!("transport call failed: {error:?}"))?;
    await_maybe_promise(result).await
}

async fn call_send(send: &Function, envelope: &Envelope) -> Result<Option<Ack>> {
    let bytes = Uint8Array::from(envelope.encode_to_vec().as_slice());
    let result = invoke(send, &bytes).await?;
    if let Ok(bytes) = result.dyn_into::<Uint8Array>() {
        let ack = Ack::decode(bytes.to_vec().as_slice())?;
        anyhow::ensure!(
            ack.uid == envelope.transport_uid,
            "relay acknowledged a different envelope"
        );
        return Ok(Some(ack));
    }
    Ok(None)
}

async fn fetch_object(fetch: &Function, page: FetchRequest) -> Result<FetchPage> {
    let request = Object::new();
    for (name, value) in [
        ("afterCursor", page.after_cursor as f64),
        ("beforeCursor", page.before_cursor as f64),
        ("limit", f64::from(page.limit)),
        ("maxBytes", f64::from(page.max_bytes)),
    ] {
        set(&request, name, JsValue::from_f64(value))?;
    }
    for (name, value) in [
        ("newestFirst", page.newest_first),
        ("currentStateOnly", page.current_state_only),
        (
            "excludeRetainedStateHistory",
            page.exclude_retained_state_history,
        ),
        ("retainedStateOnly", page.retained_state_only),
        ("excludeState", page.exclude_state),
        ("skipMessageCount", page.skip_message_count),
        ("senderScopedState", page.sender_scoped_state),
    ] {
        set(&request, name, JsValue::from_bool(value))?;
    }
    parse_fetch_page(&invoke(fetch, &request).await?)
}

fn set(target: &Object, key: &str, value: JsValue) -> Result<()> {
    Reflect::set(target, &JsValue::from_str(key), &value)
        .map_err(|error| anyhow!("failed to set {key}: {error:?}"))?;
    Ok(())
}

fn get(value: &JsValue, key: &str) -> Result<JsValue> {
    Reflect::get(value, &JsValue::from_str(key))
        .map_err(|error| anyhow!("{key} missing: {error:?}"))
}

fn get_string(value: &JsValue, key: &str) -> Result<String> {
    get(value, key)?
        .as_string()
        .ok_or_else(|| anyhow!("{key} is not a string"))
}

fn get_u64(value: &JsValue, key: &str) -> Result<u64> {
    get(value, key)?
        .as_f64()
        .map(|number| number as u64)
        .ok_or_else(|| anyhow!("{key} is not a number"))
}

fn get_bool(value: &JsValue, key: &str) -> Result<bool> {
    Ok(get(value, key)?.as_bool().unwrap_or(false))
}

fn get_bytes(value: &JsValue, key: &str) -> Result<Vec<u8>> {
    let raw = get(value, key)?;
    let array: Uint8Array = raw
        .dyn_into()
        .map_err(|_| anyhow!("{key} is not a byte array"))?;
    Ok(array.to_vec())
}

fn parse_fetch_page(value: &JsValue) -> Result<FetchPage> {
    let store_id = get_string(value, "storeId")?;
    let high_watermark = get_u64(value, "highWatermark")?;
    let message_count = get(value, "messageCount")
        .ok()
        .and_then(|value| value.as_f64())
        .map_or(0, |value| value as u64);
    let has_more = get_bool(value, "hasMore")?;
    let items_value = get(value, "items")?;
    let items_array: Array = items_value
        .dyn_into()
        .map_err(|_| anyhow!("items is not an array"))?;

    let mut items = Vec::with_capacity(items_array.length() as usize);
    for entry in items_array.iter() {
        let cursor = get_u64(&entry, "cursor")?;
        let bytes = get_bytes(&entry, "bytes")?;
        let envelope = Envelope::decode(bytes.as_slice()).ok();
        items.push(StoredEnvelope { cursor, envelope });
    }

    Ok(FetchPage {
        store_id,
        high_watermark,
        message_count,
        items,
        has_more,
        current_state_only: get(value, "currentStateOnly")
            .ok()
            .and_then(|value| value.as_bool())
            .unwrap_or(false),
    })
}
