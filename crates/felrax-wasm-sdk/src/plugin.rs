//! Plugin integration for the WebAssembly SDK.

use felrax_core::{
    platform::try_get_platform_context,
    plugin::{PLUGIN_API_VERSION, PluginCommand, PluginRequestEnvelope, PluginResponseEnvelope},
};
use serde::Deserialize;
use std::cell::Cell;
use wasm_bindgen::prelude::*;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ConnectOptions {
    id: String,
    #[serde(default)]
    capabilities: Vec<String>,
}

#[wasm_bindgen(js_name = FelraxPluginClient)]
pub struct WasmPluginClient {
    session_id: u64,
    request_counter: Cell<u64>,
}

#[wasm_bindgen(js_class = FelraxPluginClient)]
impl WasmPluginClient {
    #[wasm_bindgen(js_name = connect)]
    pub fn connect(options: JsValue) -> Result<WasmPluginClient, JsValue> {
        let options: ConnectOptions = serde_wasm_bindgen::from_value(options)
            .map_err(|error| js_error("invalid connect options", error))?;
        let context = try_get_platform_context()
            .ok_or_else(|| JsValue::from_str("Felrax is not initialized"))?;
        context
            .plugins
            .register_trusted_web_plugin(options.id.clone(), options.capabilities.clone());
        let response = context.plugins.handle_json(
            &serde_json::to_vec(&PluginRequestEnvelope {
                request_id: "wasm-connect".to_owned(),
                session_id: None,
                command: PluginCommand::Connect {
                    plugin_id: options.id,
                    api_version: PLUGIN_API_VERSION,
                    token: None,
                    capabilities: options.capabilities,
                },
            })
            .map_err(|error| js_error("unable to encode connect request", error))?,
        );
        let response: PluginResponseEnvelope = serde_json::from_slice(&response)
            .map_err(|error| js_error("invalid host response", error))?;
        if !response.ok {
            return Err(JsValue::from_str(
                &response
                    .error
                    .map(|error| format!("{}: {}", error.code, error.message))
                    .unwrap_or_else(|| "plugin connection failed".to_owned()),
            ));
        }
        Ok(Self {
            session_id: response
                .session_id
                .ok_or_else(|| JsValue::from_str("host did not return a plugin session"))?,
            request_counter: Cell::new(0),
        })
    }

    #[wasm_bindgen(getter, js_name = sessionId)]
    pub fn session_id(&self) -> u64 {
        self.session_id
    }

    pub fn request(&self, command: JsValue) -> Result<JsValue, JsValue> {
        let command: PluginCommand = serde_wasm_bindgen::from_value(command)
            .map_err(|error| js_error("invalid plugin command", error))?;
        let counter = self.request_counter.get().saturating_add(1);
        self.request_counter.set(counter);
        let context = try_get_platform_context()
            .ok_or_else(|| JsValue::from_str("Felrax is not initialized"))?;
        let response = context.plugins.handle_json(
            &serde_json::to_vec(&PluginRequestEnvelope {
                request_id: format!("wasm-{counter}"),
                session_id: Some(self.session_id),
                command,
            })
            .map_err(|error| js_error("unable to encode request", error))?,
        );
        let response: PluginResponseEnvelope = serde_json::from_slice(&response)
            .map_err(|error| js_error("invalid host response", error))?;
        serde_wasm_bindgen::to_value(&response)
            .map_err(|error| js_error("unable to convert response", error))
    }

    pub fn heartbeat(&self) -> Result<JsValue, JsValue> {
        let command = serde_wasm_bindgen::to_value(&PluginCommand::Heartbeat)
            .map_err(|error| js_error("unable to encode heartbeat", error))?;
        self.request(command)
    }

    #[wasm_bindgen(js_name = pollEvent)]
    pub fn poll_event(&self) -> Result<JsValue, JsValue> {
        let context = try_get_platform_context()
            .ok_or_else(|| JsValue::from_str("Felrax is not initialized"))?;
        let Some(event) = context.plugins.poll_json(self.session_id) else {
            return Ok(JsValue::NULL);
        };
        let value: serde_json::Value = serde_json::from_slice(&event)
            .map_err(|error| js_error("invalid plugin event", error))?;
        serde_wasm_bindgen::to_value(&value)
            .map_err(|error| js_error("unable to convert event", error))
    }

    pub fn close(&self) {
        if let Some(context) = try_get_platform_context() {
            context.plugins.disconnect(self.session_id);
        }
    }
}

fn js_error(label: &str, error: impl std::fmt::Display) -> JsValue {
    JsValue::from_str(&format!("{label}: {error}"))
}
