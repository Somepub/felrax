use crate::network::bus::NetworkBus;
use js_sys::Uint8Array;
use std::{cell::RefCell, sync::Arc};
use wasm_bindgen::prelude::*;

thread_local! {
    static BUS: RefCell<Option<Arc<NetworkBus>>> = const { RefCell::new(None) };
}

pub fn init(bus: Arc<NetworkBus>) {
    BUS.with(|cell| {
        *cell.borrow_mut() = Some(bus);
    });
}

#[wasm_bindgen(js_name = felraxSendMessage)]
pub fn felrax_send_message(bytes: Uint8Array) -> Uint8Array {
    BUS.with(|cell| {
        let bus = cell.borrow();

        let Some(bus) = bus.as_ref() else {
            return Uint8Array::new_with_length(0);
        };

        let mut input = vec![0u8; bytes.length() as usize];
        bytes.copy_to(&mut input);

        let ack = bus.receive_bytes(&input);

        Uint8Array::from(ack.as_slice())
    })
}

#[wasm_bindgen(js_name = felraxPollEvent)]
pub fn felrax_poll_event() -> JsValue {
    BUS.with(|cell| {
        let bus = cell.borrow();

        let Some(bus) = bus.as_ref() else {
            return JsValue::NULL;
        };

        let Some(bytes) = bus.try_recv_outbound_bytes() else {
            return JsValue::NULL;
        };

        Uint8Array::from(bytes.as_slice()).into()
    })
}
