//! Browser-backed settings storage for platform services.

use js_sys::{Promise, Uint8Array};
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use wasm_bindgen::{JsCast, closure::Closure};
use wasm_bindgen_futures::JsFuture;

#[derive(Clone, Copy)]
pub struct WebRecordStoreBackend {
    load: fn(&str) -> Promise,
    save: fn(&str, &Uint8Array) -> Promise,
    delete_record: fn(&str) -> Promise,
    save_tile_archive: fn(&str, &wasm_bindgen::JsValue) -> Promise,
    read_tile_archive_range: fn(&str, f64, f64, u32) -> Promise,
    delete_tile_archive: fn(&str) -> Promise,
    encryption_available: fn() -> bool,
}

impl WebRecordStoreBackend {
    pub const fn new(
        load: fn(&str) -> Promise,
        save: fn(&str, &Uint8Array) -> Promise,
        delete_record: fn(&str) -> Promise,
        save_tile_archive: fn(&str, &wasm_bindgen::JsValue) -> Promise,
        read_tile_archive_range: fn(&str, f64, f64, u32) -> Promise,
        delete_tile_archive: fn(&str) -> Promise,
        encryption_available: fn() -> bool,
    ) -> Self {
        Self {
            load,
            save,
            delete_record,
            save_tile_archive,
            read_tile_archive_range,
            delete_tile_archive,
            encryption_available,
        }
    }
}

thread_local! {
    static BACKEND: RefCell<Option<WebRecordStoreBackend>> = const { RefCell::new(None) };
    static PENDING: RefCell<BTreeMap<String, Vec<u8>>> = RefCell::new(BTreeMap::new());
    static WRITING: Cell<bool> = const { Cell::new(false) };
}

pub fn install(backend: WebRecordStoreBackend) {
    BACKEND.with(|slot| *slot.borrow_mut() = Some(backend));
}

pub async fn load(id: &str) -> Option<Vec<u8>> {
    match load_checked(id).await {
        Ok(value) => value,
        Err(error) => {
            log::error!("unable to read {id} from IndexedDB: {error}");
            None
        }
    }
}

pub async fn load_checked(id: &str) -> Result<Option<Vec<u8>>, String> {
    let Some(backend) = BACKEND.with(|slot| *slot.borrow()) else {
        return Err("browser record-store backend is not installed".to_owned());
    };

    if !(backend.encryption_available)() {
        return Err(
            "encrypted browser storage requires WebCrypto; use HTTPS or localhost".to_owned(),
        );
    }

    let value = match JsFuture::from((backend.load)(id)).await {
        Ok(value) => value,
        Err(error) => {
            return Err(format!("unable to read {id} from IndexedDB: {error:?}"));
        }
    };

    if value.is_null() || value.is_undefined() {
        return Ok(None);
    }

    match value.dyn_into::<Uint8Array>() {
        Ok(bytes) => Ok(Some(bytes.to_vec())),
        Err(_) => Err(format!("stored record {id} is not a byte array")),
    }
}

pub async fn save_checked(id: &str, payload: Vec<u8>) -> Result<(), String> {
    let Some(backend) = BACKEND.with(|slot| *slot.borrow()) else {
        return Err("browser record-store backend is not installed".to_owned());
    };
    let bytes = Uint8Array::from(payload.as_slice());
    JsFuture::from((backend.save)(id, &bytes))
        .await
        .map(|_| ())
        .map_err(|error| format!("unable to persist {id} to IndexedDB: {error:?}"))
}

pub fn delete_record(id: &str) {
    let Some(backend) = BACKEND.with(|slot| *slot.borrow()) else {
        return;
    };
    let id = id.to_owned();
    wasm_bindgen_futures::spawn_local(async move {
        if let Err(error) = JsFuture::from((backend.delete_record)(&id)).await {
            log::warn!("unable to remove browser record from IndexedDB: {error:?}");
        }
    });
}

pub async fn save_tile_archive(id: &str, file: &wasm_bindgen::JsValue) -> Result<(), String> {
    let Some(backend) = BACKEND.with(|slot| *slot.borrow()) else {
        return Err("browser record-store backend is not installed".to_owned());
    };
    if !(backend.encryption_available)() {
        return Err(
            "encrypted browser storage requires WebCrypto; use HTTPS or localhost".to_owned(),
        );
    }
    JsFuture::from((backend.save_tile_archive)(id, file))
        .await
        .map(|_| ())
        .map_err(|error| format!("unable to store encrypted tile archive in IndexedDB: {error:?}"))
}

pub async fn read_tile_archive_range(
    id: &str,
    archive_size: u64,
    offset: u64,
    length: u32,
) -> Result<Vec<u8>, String> {
    let Some(backend) = BACKEND.with(|slot| *slot.borrow()) else {
        return Err("browser record-store backend is not installed".to_owned());
    };
    let value = JsFuture::from((backend.read_tile_archive_range)(
        id,
        archive_size as f64,
        offset as f64,
        length,
    ))
    .await
    .map_err(|error| format!("unable to read encrypted tile archive from IndexedDB: {error:?}"))?;
    value
        .dyn_into::<Uint8Array>()
        .map(|bytes| bytes.to_vec())
        .map_err(|_| "browser tile archive range is not a byte array".to_owned())
}

pub fn delete_tile_archive(id: &str) {
    let Some(backend) = BACKEND.with(|slot| *slot.borrow()) else {
        return;
    };
    let id = id.to_owned();
    wasm_bindgen_futures::spawn_local(async move {
        if let Err(error) = JsFuture::from((backend.delete_tile_archive)(&id)).await {
            log::warn!("unable to remove encrypted tile archive from IndexedDB: {error:?}");
        }
    });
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

    start_writer();
}

fn start_writer() {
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
            let Some(backend) = BACKEND.with(|slot| *slot.borrow()) else {
                log::error!("browser record-store backend is not installed");
                continue;
            };

            let mut saved = false;
            for attempt in 1..=3 {
                match JsFuture::from((backend.save)(&id, &bytes)).await {
                    Ok(_) => {
                        saved = true;
                        log::debug!("persisted {id} to IndexedDB ({length} bytes)");
                        break;
                    }
                    Err(error) if attempt < 3 => {
                        log::warn!(
                            "IndexedDB write failed for {id} (attempt {attempt}/3); retrying: {error:?}"
                        );
                    }
                    Err(error) => {
                        log::error!(
                            "unable to persist {id} to IndexedDB after 3 attempts ({length} bytes): {error:?}"
                        );
                    }
                }
            }
            if !saved {
                PENDING.with(|slot| {
                    slot.borrow_mut().insert(id, payload);
                });
                schedule_retry();
                break;
            }
        }

        WRITING.with(|flag| flag.set(false));
    });
}

fn schedule_retry() {
    let Some(window) = web_sys::window() else {
        return;
    };
    let callback = Closure::once_into_js(|| {
        if PENDING.with(|slot| slot.borrow().is_empty()) {
            return;
        }
        if !WRITING.with(|flag| flag.replace(true)) {
            start_writer();
        }
    });
    let _ = window.set_timeout_with_callback_and_timeout_and_arguments_0(
        callback.as_ref().unchecked_ref(),
        2_000,
    );
}
