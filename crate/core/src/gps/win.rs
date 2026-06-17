use irox_winlocation_api::WindowsLocationAPI;
use log::{debug, error, info};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use uuid::Uuid;

use crate::felrax_message::feature::Geom;
use crate::felrax_message::{
    Envelope, Event, Feature, FeatureAdded, Pli, Point, Version, envelope, event,
};
use crate::gps::{GpsLocation, GpsSettings};
use crate::plugin::get_host_bus;
use prost_types::Timestamp;

fn now_ts() -> Timestamp {
    let d = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    Timestamp {
        seconds: d.as_secs() as i64,
        nanos: 0,
    }
}

fn windows_coord_to_location(
    windows_coord: &irox_winlocation_api::WindowsCoordinate,
) -> Option<GpsLocation> {
    let coord = windows_coord.coordinate()?;

    let altitude = coord.get_altitude().map(|a| a.value().value());
    let speed = windows_coord.speed().map(|s| s.value());
    let heading_deg = windows_coord.heading().map(|h| h.angle().value());
    let timestamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();

    Some(GpsLocation {
        latitude: coord.get_latitude().value(),
        longitude: coord.get_longitude().value(),
        accuracy: 999.0,
        altitude,
        speed,
        heading_deg,
        timestamp,
    })
}

fn publish_pli_for_location(location: &GpsLocation) {
    let bus = get_host_bus();
    let device = bus.device();

    let groups = device.active_send_groups();
    if groups.is_empty() {
        return;
    }

    for group_id in groups {
        let feature = Feature {
            uid: device.uid.clone(),
            style: None,
            pos: Some(Point {
                lat: location.latitude,
                lon: location.longitude,
            }),
            geom: Some(Geom::Pli(Pli {
                uid: device.uid.clone(),
                callsign: device.callsign.clone(),
                ts: location.timestamp,
            })),
        };

        let env = Envelope {
            version: Version::Version1 as i32,
            uid: Uuid::new_v4().to_string(),
            ts: Some(now_ts()),
            sender_uid: device.uid.clone(),
            group: group_id,
            body: Some(envelope::Body::Event(Event {
                ev: Some(event::Ev::FeatureAdded(FeatureAdded {
                    feature: Some(feature),
                })),
            })),
        };

        let _ = bus.publish_event(env);
    }
}

fn handle_location(
    location: GpsLocation,
    callback: &Arc<Mutex<Option<Box<dyn Fn(GpsLocation) + Send + 'static>>>>,
) {
    if let Some(ref cb) = *callback.lock().unwrap() {
        cb(location.clone());
    }
    publish_pli_for_location(&location);
}

pub fn start_windows_location(
    callback: Arc<Mutex<Option<Box<dyn Fn(GpsLocation) + Send + 'static>>>>,
    settings: Arc<Mutex<GpsSettings>>,
) -> Result<(), String> {
    thread::spawn(move || match WindowsLocationAPI::connect() {
        Ok(api) => {
            info!("Connected to Windows Location API");

            let last_sent: Arc<Mutex<Instant>> = Arc::new(Mutex::new(
                Instant::now()
                    .checked_sub(Duration::from_secs(3600))
                    .unwrap_or(Instant::now()),
            ));

            let cb = callback.clone();
            let settings_cb = settings.clone();
            let last_sent_cb = last_sent.clone();

            let _handler = api.on_location_changed(move |windows_coord| {
                let (enabled, interval_ms) = {
                    let s = settings_cb.lock().unwrap();
                    (s.enabled, s.interval_ms)
                };

                if !enabled {
                    return;
                }

                let elapsed = last_sent_cb.lock().unwrap().elapsed().as_millis() as u64;
                if elapsed < interval_ms {
                    debug!(
                        "Skipping GPS callback: elapsed={}ms < interval={}ms",
                        elapsed, interval_ms
                    );
                    return;
                }

                if let Some(location) = windows_coord_to_location(&windows_coord) {
                    debug!("Got Windows location: {:?}", location);
                    handle_location(location, &cb);
                    *last_sent_cb.lock().unwrap() = Instant::now();
                }
            });

            if settings.lock().unwrap().enabled {
                match api.get_location() {
                    Ok(windows_coord) => {
                        if let Some(location) = windows_coord_to_location(&windows_coord) {
                            debug!("Got Windows location: {:?}", location);
                            handle_location(location, &callback);
                        }
                    }
                    Err(e) => {
                        error!("Failed to get initial location: {}", e);
                    }
                }
            }

            loop {
                thread::sleep(Duration::from_secs(1));
            }
        }
        Err(e) => {
            error!("Failed to initialize Windows Location API: {}", e);
        }
    });

    Ok(())
}
