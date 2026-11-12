//! Serial handling for GPS providers.

use super::nmea::{NmeaState, parse_nmea};
use super::{GpsSettings, LocationFixState, LocationProviderKind, LocationStatus};
use crate::dispatcher::{DispatcherEvent, DispatcherHandle};
use serialport::SerialPort;
use std::{
    io::{self, BufRead, BufReader},
    sync::mpsc,
    thread,
    time::Duration,
};

const DEFAULT_BAUD_RATE: u32 = 9600;
const RECONNECT_DELAY: Duration = Duration::from_secs(2);

pub fn available_serial_ports() -> Vec<String> {
    serialport::available_ports()
        .map(|ports| ports.into_iter().map(|port| port.port_name).collect())
        .unwrap_or_default()
}

pub(crate) fn run_serial(
    dispatcher: DispatcherHandle,
    settings: std::sync::Arc<std::sync::Mutex<GpsSettings>>,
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
