//! Serial handling for GPS providers.

use super::super::nmea::{NmeaState, parse_nmea};
use super::super::{LocationEndpoints, LocationProvider, LocationProviderWorker};
use super::{LocationFixState, LocationProviderKind, LocationSettings, LocationStatus};
use crate::dispatcher::{DispatcherEvent, DispatcherHandle};
use serialport::SerialPort;
use std::{
    io::{self, BufRead, BufReader},
    sync::{Arc, Mutex, mpsc},
    thread,
    time::Duration,
};

const DEFAULT_BAUD_RATE: u32 = 9600;
const RECONNECT_DELAY: Duration = Duration::from_secs(2);

pub(crate) struct SerialLocationProvider {
    dispatcher: DispatcherHandle,
    settings: Arc<Mutex<LocationSettings>>,
    port_name: Arc<Mutex<String>>,
    baud_rate: Arc<Mutex<u32>>,
    worker: LocationProviderWorker,
}

impl SerialLocationProvider {
    pub(crate) fn new(dispatcher: DispatcherHandle) -> Self {
        Self {
            dispatcher,
            settings: Arc::new(Mutex::new(LocationSettings::default())),
            port_name: Arc::new(Mutex::new(String::new())),
            baud_rate: Arc::new(Mutex::new(DEFAULT_BAUD_RATE)),
            worker: LocationProviderWorker::new(),
        }
    }

    fn restart_if_running(&self) {
        if self.worker.is_running() {
            let _ = self.worker.stop();
            let _ = self.start_updates();
        }
    }
}

impl LocationProvider for SerialLocationProvider {
    fn configure_endpoints(&self, endpoints: &LocationEndpoints) {
        let changed = {
            let mut port = self
                .port_name
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let mut baud = self
                .baud_rate
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let changed =
                *port != endpoints.serial_port.trim() || *baud != endpoints.serial_baud_rate;
            *port = endpoints.serial_port.trim().to_owned();
            *baud = endpoints.serial_baud_rate;
            changed
        };
        if changed {
            self.restart_if_running();
        }
    }

    fn apply_settings(&self, settings: LocationSettings) {
        let changed = {
            let mut current = self
                .settings
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if *current == settings {
                false
            } else {
                *current = settings;
                true
            }
        };
        if changed {
            self.restart_if_running();
        }
    }

    fn start_updates(&self) -> Result<(), String> {
        let dispatcher = self.dispatcher.clone();
        let settings = self.settings.clone();
        let port_name = self
            .port_name
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone();
        let baud_rate = *self
            .baud_rate
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        self.worker.start("felrax-serial-location", move |stop_rx| {
            run_serial(dispatcher, settings, port_name, baud_rate, stop_rx);
        })
    }

    fn stop_updates(&self) -> Result<(), String> {
        self.worker.stop()
    }
}

pub fn available_serial_ports() -> Vec<String> {
    serialport::available_ports()
        .map(|ports| ports.into_iter().map(|port| port.port_name).collect())
        .unwrap_or_default()
}

pub(crate) fn run_serial(
    dispatcher: DispatcherHandle,
    settings: std::sync::Arc<std::sync::Mutex<LocationSettings>>,
    port_name: String,
    baud_rate: u32,
    stop_rx: mpsc::Receiver<()>,
) {
    let port_name = port_name.trim().to_owned();
    let baud_rate = if baud_rate == 0 {
        DEFAULT_BAUD_RATE
    } else {
        baud_rate
    };

    if port_name.is_empty() {
        log::warn!("Serial GPS selected but no serial port is configured");
        dispatcher.dispatch(DispatcherEvent::LocationStatus(LocationStatus::now(
            LocationProviderKind::SerialGps,
            LocationFixState::Unavailable,
            false,
        )));
        return;
    }

    dispatcher.dispatch(DispatcherEvent::LocationStatus(LocationStatus::now(
        LocationProviderKind::SerialGps,
        LocationFixState::Searching,
        true,
    )));

    let mut reader = None;
    let mut nmea = NmeaState::default();
    let mut last_open_error = None;

    loop {
        if stop_rx.try_recv().is_ok() {
            break;
        }

        if reader.is_none() {
            match open_serial(&port_name, baud_rate) {
                Ok(port) => {
                    log::info!("Connected to serial GPS port={port_name} baud={baud_rate}");
                    reader = Some(BufReader::new(port));
                    last_open_error = None;
                    dispatcher.dispatch(DispatcherEvent::LocationStatus(LocationStatus::now(
                        LocationProviderKind::SerialGps,
                        LocationFixState::Searching,
                        true,
                    )));
                }
                Err(error) => {
                    if last_open_error.as_deref() != Some(error.as_str()) {
                        log::warn!("Failed to open serial GPS port {port_name}: {error}");
                        last_open_error = Some(error);
                        dispatcher.dispatch(DispatcherEvent::LocationStatus(LocationStatus::now(
                            LocationProviderKind::SerialGps,
                            LocationFixState::Unavailable,
                            false,
                        )));
                    }
                    if stop_rx.recv_timeout(RECONNECT_DELAY).is_ok() {
                        break;
                    }
                    continue;
                }
            }
        }

        let Some(serial_reader) = reader.as_mut() else {
            continue;
        };
        let mut line = String::new();
        match serial_reader.read_line(&mut line) {
            Ok(0) => {
                reader = None;
            }
            Ok(_) => {
                if let Some(location) = parse_nmea(&line, &mut nmea) {
                    dispatcher.dispatch(DispatcherEvent::Gps(location));
                    dispatcher.dispatch(DispatcherEvent::LocationStatus(LocationStatus::now(
                        LocationProviderKind::SerialGps,
                        LocationFixState::Fix,
                        true,
                    )));
                }
            }
            Err(error) if error.kind() == io::ErrorKind::TimedOut => {}
            Err(error) => {
                log::warn!("Serial GPS read failed on {port_name}: {error}");
                reader = None;
            }
        }

        let (enabled, interval_ms) = {
            let settings = settings
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            (settings.enabled, settings.interval_ms)
        };
        if !enabled {
            thread::sleep(Duration::from_millis(100));
        } else if interval_ms > 0 {
            thread::sleep(Duration::from_millis(interval_ms.min(100)));
        }
    }

    dispatcher.dispatch(DispatcherEvent::LocationStatus(LocationStatus::now(
        LocationProviderKind::SerialGps,
        LocationFixState::Disabled,
        false,
    )));
}

fn open_serial(port_name: &str, baud_rate: u32) -> Result<Box<dyn SerialPort>, String> {
    serialport::new(port_name, baud_rate)
        .timeout(Duration::from_secs(1))
        .open()
        .map_err(|error| error.to_string())
}
