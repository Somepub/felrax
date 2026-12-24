//! Browser-backed settings storage for the WebAssembly SDK.

use felrax_core::platform::web_store::WebRecordStoreBackend;
use js_sys::{Promise, Uint8Array};
use wasm_bindgen::prelude::{JsValue, wasm_bindgen};

#[cfg(target_arch = "wasm32")]
use felrax_core::platform::web_store::install as install_web_store;

#[wasm_bindgen(module = "/record_store.js")]
extern "C" {
    #[wasm_bindgen(js_name = loadRecord)]
    fn load_record(id: &str) -> Promise;

    #[wasm_bindgen(js_name = saveRecord)]
    fn save_record(id: &str, bytes: &Uint8Array) -> Promise;

    #[wasm_bindgen(js_name = deleteRecord)]
    fn delete_record(id: &str) -> Promise;

    #[wasm_bindgen(js_name = saveTileArchive)]
    fn save_tile_archive(id: &str, file: &JsValue) -> Promise;

    #[wasm_bindgen(js_name = readTileArchiveRange)]
    fn read_tile_archive_range(id: &str, size: f64, offset: f64, length: u32) -> Promise;

    #[wasm_bindgen(js_name = deleteTileArchive)]
    fn delete_tile_archive(id: &str) -> Promise;

    #[wasm_bindgen(js_name = encryptionAvailable)]
    fn encryption_available() -> bool;
}

pub fn install() {
    install_web_store(WebRecordStoreBackend::new(
        load_record,
        save_record,
        delete_record,
        save_tile_archive,
        read_tile_archive_range,
        delete_tile_archive,
        encryption_available,
    ));
}
