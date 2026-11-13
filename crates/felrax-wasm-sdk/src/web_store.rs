//! Browser-backed settings storage for the WebAssembly SDK.

#[cfg(target_arch = "wasm32")]
use felrax_core::platform::web_store::install as install_web_store;

use felrax_core::platform::web_store::WebRecordStoreBackend;
use js_sys::{Promise, Uint8Array};
use wasm_bindgen::prelude::*;

#[wasm_bindgen(module = "/record_store.js")]
extern "C" {
    #[wasm_bindgen(js_name = loadRecord)]
    fn load_record(id: &str) -> Promise;

    #[wasm_bindgen(js_name = saveRecord)]
    fn save_record(id: &str, bytes: &Uint8Array) -> Promise;

    #[wasm_bindgen(js_name = encryptionAvailable)]
    fn encryption_available() -> bool;
}

pub fn install() {
    install_web_store(WebRecordStoreBackend::new(
        load_record,
        save_record,
        encryption_available,
    ));
}
