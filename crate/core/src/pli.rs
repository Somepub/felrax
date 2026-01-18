use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Pli {
    pub lat: f64,
    pub lon: f64,
    pub device_id: String,
    pub timestamp: u64,
}

impl Pli {
    pub fn new(lat: f64, lon: f64, device_id: String) -> Self {
        Self {
            lat,
            lon,
            device_id,
            timestamp: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_secs(),
        }
    }

    pub fn my_position(lat: f64, lon: f64) -> Self {
        Self::new(lat, lon, "self".to_string())
    }

    pub fn other_device(lat: f64, lon: f64, device_id: String) -> Self {
        Self::new(lat, lon, device_id)
    }
}
