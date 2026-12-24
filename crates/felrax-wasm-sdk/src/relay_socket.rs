//! Protobuf request matching for the browser WebSocket transport.

use felrax_network_engine::{
    RELAY_WEBSOCKET_PROTOCOL,
    proto::message::{Envelope, FetchRequest, RelayFrame, UpdateSubscription, relay_frame::Body},
};
use gloo_timers::callback::Timeout;
use js_sys::{Function, Promise, Uint8Array};
use prost::Message as _;
use std::cell::RefCell;
use tokio::sync::oneshot;
use wasm_bindgen::prelude::{JsValue, wasm_bindgen};
use wasm_bindgen_futures::future_to_promise;

type Reply = Result<Vec<u8>, String>;

struct Pending {
    id: u32,
    frame: Vec<u8>,
    reply: oneshot::Sender<Reply>,
    timeout: Option<Timeout>,
}

#[derive(Clone, Copy)]
enum Lane {
    Publish,
    History,
    Subscription,
}

#[derive(Default)]
struct State {
    ready: bool,
    stopped: bool,
    next_id: u32,
    publish: Option<Pending>,
    history: Option<Pending>,
    subscription: Option<Pending>,
}

impl State {
    fn slot(&mut self, lane: Lane) -> &mut Option<Pending> {
        match lane {
            Lane::Publish => &mut self.publish,
            Lane::History => &mut self.history,
            Lane::Subscription => &mut self.subscription,
        }
    }

    fn allocate_id(&mut self) -> u32 {
        loop {
            self.next_id = self.next_id.wrapping_add(1).max(1);
            if self
                .publish
                .as_ref()
                .is_none_or(|pending| pending.id != self.next_id)
                && self
                    .history
                    .as_ref()
                    .is_none_or(|pending| pending.id != self.next_id)
                && self
                    .subscription
                    .as_ref()
                    .is_none_or(|pending| pending.id != self.next_id)
            {
                return self.next_id;
            }
        }
    }
}

#[wasm_bindgen]
pub struct RelaySocket {
    state: RefCell<State>,
    write: Function,
    close: Function,
    timeout_ms: u32,
}

#[wasm_bindgen]
impl RelaySocket {
    #[wasm_bindgen(constructor)]
    pub fn new(write: Function, close: Function, timeout_ms: u32) -> Self {
        Self {
            state: RefCell::default(),
            write,
            close,
            timeout_ms,
        }
    }

    pub fn protocol(&self) -> String {
        RELAY_WEBSOCKET_PROTOCOL.to_owned()
    }

    pub fn send(&self, bytes: &[u8]) -> Result<Promise, JsValue> {
        let envelope = Envelope::decode(bytes).map_err(js_error)?;
        self.request(Lane::Publish, Body::Publish(envelope))
    }

    #[wasm_bindgen(js_name = fetchProtobuf)]
    pub fn fetch_protobuf(&self, bytes: &[u8]) -> Result<Promise, JsValue> {
        let request = FetchRequest::decode(bytes).map_err(js_error)?;
        self.request(Lane::History, Body::Fetch(request))
    }

    #[wasm_bindgen(js_name = updateSubscription)]
    pub fn update_subscription(&self, groups: JsValue) -> Result<Promise, JsValue> {
        let groups: Vec<String> = serde_wasm_bindgen::from_value(groups).map_err(js_error)?;
        self.request(
            Lane::Subscription,
            Body::UpdateSubscription(UpdateSubscription { groups }),
        )
    }

    pub fn ready(&self) {
        let mut state = self.state.borrow_mut();
        if state.stopped || state.ready {
            return;
        }
        state.ready = true;
        drop(state);
        self.transmit(Lane::Publish);
    }

    pub fn disconnected(&self) {
        let mut state = self.state.borrow_mut();
        state.ready = false;
        if let Some(publish) = state.publish.as_mut() {
            publish.timeout = None;
        }
        // History restarts at the last committed checkpoint. A publish keeps
        // its envelope UID and can be retried if the relay's acknowledgment was lost.
        fail(
            state.history.take(),
            "Felrax WebSocket disconnected during history fetch",
        );
        fail(
            state.subscription.take(),
            "Felrax WebSocket disconnected during subscription update",
        );
    }

    pub fn stop(&self) {
        let mut state = self.state.borrow_mut();
        state.stopped = true;
        state.ready = false;
        fail(state.history.take(), "Felrax WebSocket stopped");
        fail(state.publish.take(), "Felrax WebSocket stopped");
        fail(state.subscription.take(), "Felrax WebSocket stopped");
    }

    /// Decode one server frame and return an unsolicited envelope, if any.
    pub fn receive(&self, bytes: &[u8]) -> Result<Option<Vec<u8>>, JsValue> {
        let RelayFrame { request_id, body } = RelayFrame::decode(bytes).map_err(js_error)?;
        let mut state = self.state.borrow_mut();
        if !state.ready {
            return Err(js_error("Felrax WebSocket is not ready"));
        }
        let (lane, reply) = match body {
            Some(Body::Live(envelope)) if request_id == 0 => {
                return Ok(Some(envelope.encode_to_vec()));
            }
            Some(Body::Ack(ack)) => (Lane::Publish, Ok(ack.encode_to_vec())),
            Some(Body::Page(page)) => (Lane::History, Ok(page.encode_to_vec())),
            Some(Body::SubscriptionAck(ack)) if ack.ok => {
                (Lane::Subscription, Ok(ack.encode_to_vec()))
            }
            Some(Body::SubscriptionAck(ack)) => (
                Lane::Subscription,
                Err(if ack.error.is_empty() {
                    "Felrax server rejected the group subscription update".to_owned()
                } else {
                    ack.error
                }),
            ),
            Some(Body::Error(error)) => (Lane::History, Err(error)),
            _ => return Err(js_error("unexpected Felrax WebSocket frame")),
        };
        let slot = state.slot(lane);
        if slot.as_ref().is_none_or(|pending| pending.id != request_id) {
            return Err(js_error(
                "Felrax WebSocket response has no matching request",
            ));
        }
        if let Some(pending) = slot.take() {
            let _ = pending.reply.send(reply);
        }
        Ok(None)
    }
}

impl RelaySocket {
    fn request(&self, lane: Lane, body: Body) -> Result<Promise, JsValue> {
        let (send, receive) = oneshot::channel();
        {
            let mut state = self.state.borrow_mut();
            if state.stopped || (!state.ready && !matches!(lane, Lane::Publish)) {
                return Err(js_error("Felrax WebSocket is unavailable"));
            }
            if state.slot(lane).is_some() {
                return Err(js_error(
                    "Felrax WebSocket is already awaiting a reply for this operation",
                ));
            }
            let id = state.allocate_id();
            *state.slot(lane) = Some(Pending {
                id,
                frame: RelayFrame {
                    request_id: id,
                    body: Some(body),
                }
                .encode_to_vec(),
                reply: send,
                timeout: None,
            });
        }
        self.transmit(lane);
        // The promise owns the receiver so it can settle after the socket has
        // been stopped and the JavaScript handle has been released.
        Ok(future_to_promise(async move {
            let bytes = receive.await.map_err(js_error)?.map_err(js_error)?;
            Ok(Uint8Array::from(bytes.as_slice()).into())
        }))
    }

    fn transmit(&self, lane: Lane) {
        let bytes = {
            let mut state = self.state.borrow_mut();
            if !state.ready {
                return;
            }
            let Some(pending) = state.slot(lane).as_mut() else {
                return;
            };
            let close = self.close.clone();
            pending.timeout = Some(Timeout::new(self.timeout_ms, move || {
                let _ = close.call0(&JsValue::NULL);
            }));
            Uint8Array::from(pending.frame.as_slice())
        };
        if self.write.call1(&JsValue::NULL, &bytes).is_err() {
            let _ = self.close.call0(&JsValue::NULL);
        }
    }
}

fn fail(pending: Option<Pending>, error: &str) {
    if let Some(pending) = pending {
        let _ = pending.reply.send(Err(error.to_owned()));
    }
}

fn js_error(error: impl std::fmt::Display) -> JsValue {
    js_sys::Error::new(&error.to_string()).into()
}
