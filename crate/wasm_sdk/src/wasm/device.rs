use crate::device::Device;
use crate::group::GroupId;
use wasm_bindgen::prelude::*;

#[wasm_bindgen]
pub struct WasmDevice {
    inner: Device,
}

#[wasm_bindgen]
impl WasmDevice {
    #[wasm_bindgen(constructor)]
    pub fn new() -> Self {
        Self {
            inner: Device::generate_default(),
        }
    }

    #[wasm_bindgen]
    pub fn from_json(json: &str) -> Result<WasmDevice, JsValue> {
        let device: Device = serde_json::from_str(json)
            .map_err(|e| JsValue::from_str(&format!("Invalid device JSON: {}", e)))?;
        Ok(Self { inner: device })
    }

    #[wasm_bindgen]
    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(&self.inner).unwrap_or_default()
    }

    #[wasm_bindgen(getter)]
    pub fn uid(&self) -> String {
        self.inner.uid.clone()
    }

    #[wasm_bindgen(getter)]
    pub fn callsign(&self) -> String {
        self.inner.callsign.clone()
    }

    #[wasm_bindgen(setter)]
    pub fn set_callsign(&mut self, callsign: String) {
        self.inner.set_callsign(callsign);
    }

    #[wasm_bindgen(getter)]
    pub fn location_enabled(&self) -> bool {
        self.inner.location_enabled
    }

    #[wasm_bindgen(setter)]
    pub fn set_location_enabled(&mut self, v: bool) {
        self.inner.location_enabled = v;
    }

    #[wasm_bindgen]
    pub fn location_source(&self) -> String {
        self.inner.location_source.label().to_string()
    }

    #[wasm_bindgen]
    pub fn set_location_source(&mut self, idx: u32) {
        self.inner.location_source = match idx {
            1 => crate::device::LocationSource::GpsOnly,
            2 => crate::device::LocationSource::NetworkOnly,
            _ => crate::device::LocationSource::Auto,
        };
    }

    #[wasm_bindgen]
    pub fn reporting_rate(&self) -> String {
        self.inner.reporting_rate.label().to_string()
    }

    #[wasm_bindgen]
    pub fn set_reporting_rate(&mut self, idx: u32) {
        use crate::device::ReportingRate;
        self.inner.reporting_rate = match idx {
            1 => ReportingRate::Fast,
            2 => ReportingRate::BatterySaver,
            3 => ReportingRate::Manual,
            _ => ReportingRate::Default,
        };
    }

    #[wasm_bindgen(getter)]
    pub fn manual_interval_seconds(&self) -> u32 {
        self.inner.manual_interval_seconds
    }

    #[wasm_bindgen(setter)]
    pub fn set_manual_interval_seconds(&mut self, v: u32) {
        self.inner.manual_interval_seconds = v;
    }

    #[wasm_bindgen]
    pub fn group_names(&self) -> String {
        let names: Vec<&str> = self.inner.groups.keys().map(|s| s.as_str()).collect();
        serde_json::to_string(&names).unwrap_or_default()
    }

    #[wasm_bindgen]
    pub fn add_group(&mut self, name: String) {
        self.inner.add_group(name);
    }

    #[wasm_bindgen]
    pub fn remove_group(&mut self, name: String) {
        self.inner.remove_group(&name);
    }

    #[wasm_bindgen]
    pub fn is_in_group(&self, group_id: u32) -> bool {
        self.inner.is_in_group(group_id)
    }

    #[wasm_bindgen]
    pub fn active_send_groups(&self) -> String {
        let ids: Vec<GroupId> = self.inner.active_send_groups();
        serde_json::to_string(&ids).unwrap_or_default()
    }

    #[wasm_bindgen]
    pub fn reporting_interval_ms(&self) -> u32 {
        self.inner
            .reporting_rate
            .interval_seconds(self.inner.manual_interval_seconds)
            * 1000
    }
}
