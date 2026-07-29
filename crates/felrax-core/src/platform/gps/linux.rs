use crate::{
    dispatcher::{DispatcherEvent, DispatcherHandle},
    platform::gps::{GpsLocation, GpsSettings},
};

use chrono::{DateTime, Utc};

use gpsd_client::{GPS, GPSData};

use log::{error, info};

use std::{
    sync::{Arc, Mutex, mpsc},
    thread::{self, JoinHandle},
    time::Duration,
};

pub struct LinuxGpsManager {
    dispatcher: DispatcherHandle,
    settings: Arc<Mutex<GpsSettings>>,
    stop_tx: Mutex<Option<mpsc::Sender<()>>>,
    thread_handle: Mutex<Option<JoinHandle<()>>>,
}

impl LinuxGpsManager {
    pub fn new(dispatcher: DispatcherHandle) -> Self {
        Self {
            dispatcher,
            settings: Arc::new(Mutex::new(GpsSettings::default())),
            stop_tx: Mutex::new(None),
            thread_handle: Mutex::new(None),
        }
    }

    pub fn apply_settings(&self, enabled: bool, interval_ms: i64, _source: i32) {
        let mut settings = self.settings.lock().unwrap();

        settings.enabled = enabled;
        settings.interval_ms = interval_ms.max(100) as u64;
    }

    pub fn start_location_updates(&self) -> Result<(), String> {
        if self.thread_handle.lock().unwrap().is_some() {
            return Ok(());
        }

        let (stop_tx, stop_rx) = mpsc::channel();

        let dispatcher = self.dispatcher.clone();
        let settings = self.settings.clone();

        *self.stop_tx.lock().unwrap() = Some(stop_tx);

        let handle = thread::spawn(move || {
            run_gpsd(dispatcher, settings, stop_rx);
        });

        *self.thread_handle.lock().unwrap() = Some(handle);

        Ok(())
    }

    pub fn stop_location_updates(&self) -> Result<(), String> {
        if let Some(tx) = self.stop_tx.lock().unwrap().take() {
            let _ = tx.send(());
        }

        if let Some(handle) = self.thread_handle.lock().unwrap().take() {
            let _ = handle.join();
        }

        Ok(())
    }
}

fn run_gpsd(
    dispatcher: DispatcherHandle,
    settings: Arc<Mutex<GpsSettings>>,
    stop_rx: mpsc::Receiver<()>,
) {
    let mut gps = match GPS::connect() {
        Ok(gps) => {
            info!("Connected to gpsd");
            gps
        }

        Err(error) => {
            error!("Failed to connect to gpsd: {error}");
            return;
        }
    };

    loop {
        if stop_rx.try_recv().is_ok() {
            break;
        }

        let (enabled, interval_ms) = {
            let settings = settings.lock().unwrap();

            (settings.enabled, settings.interval_ms)
        };

        if !enabled {
            thread::sleep(Duration::from_millis(500));

            continue;
        }

        let data: GPSData = match gps.current_data() {
            Ok(data) => data,
            Err(error) => {
                error!("gpsd read error: {error}");
                break;
            }
        };

        if data.lat == 0.0 && data.lon == 0.0 {
            thread::sleep(Duration::from_millis(interval_ms));
            continue;
        }

        let location = GpsLocation {
            latitude: data.lat,
            longitude: data.lon,
            altitude: Some(data.alt as f64),
            speed: Some(data.speed as f64),
            heading_deg: Some(data.track as f64),
            accuracy: 100.0,
            timestamp: gps_time_to_epoch(&data.time).unwrap_or_default() as u64,
            origin: crate::platform::gps::GpsOrigin::Device,
        };

        dispatcher.dispatch(DispatcherEvent::Gps(location));

        thread::sleep(Duration::from_millis(interval_ms));
    }

    gps.close();
}

fn gps_time_to_epoch(time: &str) -> Option<i64> {
    DateTime::parse_from_rfc3339(time)
        .ok()
        .map(|dt| dt.with_timezone(&Utc).timestamp())
}
