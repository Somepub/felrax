use irox_winlocation_api::WindowsLocationAPI;
use log::{debug, error, info};
use std::sync::{Arc, Mutex};
use std::thread;

use crate::gps::GpsLocation;

pub fn start_windows_location(
    callback: Arc<Mutex<Option<Box<dyn Fn(GpsLocation) + Send + 'static>>>>,
) -> Result<(), String> {
    thread::spawn(move || match WindowsLocationAPI::connect() {
        Ok(api) => {
            info!("Connected to Windows Location API");

            let cb = callback.clone();
            let _handler = api.on_location_changed(move |windows_coord| {
                if let Some(coord) = windows_coord.coordinate() {
                    debug!("Got Windows location: {:?}", coord);
                    let altitude = match coord.get_altitude() {
                        Some(alt) => Some(alt.value().value()),
                        None => None,
                    };

                    let speed = match windows_coord.speed() {
                        Some(s) => Some(s.value()),
                        None => None,
                    };

                    let heading_deg = match windows_coord.heading() {
                        Some(h) => Some(h.angle().value()),
                        None => None,
                    };

                    let timestamp = match windows_coord.timestamp() {
                        Some(ts) => ts.get_time().get_seconds() as u64,
                        None => std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .unwrap_or_default()
                            .as_secs(),
                    };

                    let location = GpsLocation {
                        latitude: coord.get_latitude().value(),
                        longitude: coord.get_longitude().value(),
                        accuracy: 999.0,
                        altitude,
                        speed,
                        heading_deg,
                        timestamp,
                    };

                    if let Some(ref cb) = *callback.lock().unwrap() {
                        cb(location);
                    }
                }
            });

            match api.get_location() {
                Ok(windows_coord) => {
                    if let Some(coord) = windows_coord.coordinate() {
                        debug!("Got Windows location: {:?}", coord);
                        let altitude = match coord.get_altitude() {
                            Some(alt) => Some(alt.value().value()),
                            None => None,
                        };

                        let speed = match windows_coord.speed() {
                            Some(s) => Some(s.value()),
                            None => None,
                        };

                        let heading_deg = match windows_coord.heading() {
                            Some(h) => Some(h.angle().value()),
                            None => None,
                        };

                        let timestamp = match windows_coord.timestamp() {
                            Some(ts) => ts.get_time().get_seconds() as u64,
                            None => std::time::SystemTime::now()
                                .duration_since(std::time::UNIX_EPOCH)
                                .unwrap_or_default()
                                .as_secs(),
                        };

                        let location = GpsLocation {
                            latitude: coord.get_latitude().value(),
                            longitude: coord.get_longitude().value(),
                            accuracy: 999.0, // Is it possible to get this value?
                            altitude: altitude,
                            speed: speed,
                            heading_deg: heading_deg,
                            timestamp: timestamp,
                        };

                        if let Some(ref cb) = *cb.lock().unwrap() {
                            cb(location);
                        }
                    }
                }
                Err(e) => {
                    error!("Failed to get initial location: {}", e);
                }
            }

            loop {
                thread::sleep(std::time::Duration::from_secs(1));
            }
        }
        Err(e) => {
            error!("Failed to initialize Windows Location API: {}", e);
        }
    });

    Ok(())
}
