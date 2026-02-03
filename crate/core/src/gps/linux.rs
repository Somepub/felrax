use chrono::{DateTime, Utc};
use gpsd_client::{GPS, GPSData};
use log::{error, info};
use std::{
    sync::{Arc, Mutex},
    thread,
    time::Duration,
};

use crate::gps::GpsLocation;

pub fn start_gpsd(
    callback: Arc<Mutex<Option<Box<dyn Fn(GpsLocation) + Send + 'static>>>>,
) -> Result<(), String> {
    thread::spawn(move || {
        let mut gps = match GPS::connect() {
            Ok(g) => {
                info!("Connected to gpsd");
                g
            }
            Err(e) => {
                error!("Failed to connect to gpsd: {e}");
                return;
            }
        };

        loop {
            let data: GPSData = match gps.current_data() {
                Ok(d) => d,
                Err(e) => {
                    error!("gpsd read error: {e}");
                    break;
                }
            };

            // gpsd_client always gives f64s, but may be 0.0 before fix
            if data.lat == 0.0 && data.lon == 0.0 {
                thread::sleep(Duration::from_millis(1000));
                continue;
            }

            let location = GpsLocation {
                latitude: data.lat,
                longitude: data.lon,
                altitude: Some(data.alt as f64),
                speed: Some(data.speed as f64),
                accuracy: 100.0, // TODO: Implement accuracy calculation
                timestamp: gps_time_to_epoch(&data.time).unwrap() as u64,
                heading_deg: Some(data.track as f64),
            };

            if let Some(cb) = callback.lock().unwrap().as_ref() {
                cb(location);
            }

            // gpsd_client is blocking but polite sleeping avoids tight loop
            thread::sleep(Duration::from_millis(1000));
        }

        gps.close();
    });

    Ok(())
}

fn gps_time_to_epoch(time: &str) -> Option<i64> {
    DateTime::parse_from_rfc3339(time)
        .ok()
        .map(|dt| dt.with_timezone(&Utc).timestamp())
}
