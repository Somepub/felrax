use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Pli {
    pub id: String,
    pub lat: f64,
    pub lon: f64,
    pub altitude: f64,
    pub accuracy: f64,
    pub speed: f64,
    pub heading: f64,
    pub device_id: String,
    pub timestamp: u64,
}

impl Pli {
    pub fn new(
        id: String,
        lat: f64,
        lon: f64,
        altitude: f64,
        accuracy: f64,
        speed: f64,
        heading: f64,
        device_id: String,
    ) -> Self {
        Self {
            id,
            lat,
            lon,
            altitude,
            accuracy,
            speed,
            heading,
            device_id,
            timestamp: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_secs(),
        }
    }
}
