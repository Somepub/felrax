use js_sys::{Promise, Uint8Array};
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::JsFuture;

#[wasm_bindgen(module = "/js/profile_store.js")]
extern "C" {
    #[wasm_bindgen(js_name = loadRecord)]
    fn load_record(id: &str) -> Promise;

    #[wasm_bindgen(js_name = saveRecord)]
    fn save_record(id: &str, bytes: &Uint8Array) -> Promise;

    #[wasm_bindgen(js_name = encryptionAvailable)]
    fn encryption_available() -> bool;
}

thread_local! {
    static PENDING: RefCell<BTreeMap<String, Vec<u8>>> = RefCell::new(BTreeMap::new());
    static WRITING: Cell<bool> = const { Cell::new(false) };
}

pub async fn load(id: &str) -> Option<Vec<u8>> {
    if !encryption_available() {
        log::warn!(
            "WebCrypto is unavailable (insecure origin?); the stored profile is kept unencrypted"
        );
    }

    let value = match JsFuture::from(load_record(id)).await {
        Ok(value) => value,
        Err(error) => {
            log::error!("unable to read {id} from IndexedDB: {error:?}");
            return None;
        }
    };

    if value.is_null() || value.is_undefined() {
        return None;
    }

    match value.dyn_into::<Uint8Array>() {
        Ok(bytes) => Some(bytes.to_vec()),
        Err(_) => {
            log::error!("stored record {id} is not a byte array");
            None
        }
    }
}

pub fn queue_save(id: &str, json: String) {
    queue_save_bytes(id, json.into_bytes());
}

pub fn queue_save_bytes(id: &str, payload: Vec<u8>) {
    PENDING.with(|slot| {
        slot.borrow_mut().insert(id.to_owned(), payload);
    });

    if WRITING.with(|flag| flag.replace(true)) {
        return;
    }

    wasm_bindgen_futures::spawn_local(async move {
        loop {
            let Some((id, payload)) = PENDING.with(|slot| {
                let mut pending = slot.borrow_mut();
                let next = pending.keys().next().cloned();
                next.and_then(|key| pending.remove_entry(&key))
            }) else {
                break;
            };

            let bytes = Uint8Array::from(payload.as_slice());
            let length = payload.len();

            match JsFuture::from(save_record(&id, &bytes)).await {
                Ok(_) => log::debug!("persisted {id} to IndexedDB ({length} bytes)"),
                Err(error) => {
                    log::error!("unable to persist {id} to IndexedDB ({length} bytes): {error:?}")
                }
            }
        }

        WRITING.with(|flag| flag.set(false));
    });
}
