//! NMEA location provider receiving sentences over UDP.

use super::super::nmea::{NmeaState, parse_nmea};
use super::super::{LocationEndpoints, LocationProvider, LocationProviderWorker, LocationSettings};
use super::{LocationFixState, LocationProviderKind, LocationStatus};
use crate::dispatcher::{DispatcherEvent, DispatcherHandle};
use std::{
    net::UdpSocket,
    sync::{Arc, Mutex, mpsc},
    time::{Duration, Instant},
};

const DEFAULT_PORT: u16 = 4350;
const PACKET_TIMEOUT: Duration = Duration::from_secs(15);
const BIND_RETRY_INTERVAL: Duration = Duration::from_secs(1);

pub(crate) struct NmeaUdpLocationProvider {
    dispatcher: DispatcherHandle,
    port: Arc<Mutex<u16>>,
    worker: LocationProviderWorker,
}

impl NmeaUdpLocationProvider {
    pub(crate) fn new(dispatcher: DispatcherHandle) -> Self {
        Self {
            dispatcher,
            port: Arc::new(Mutex::new(DEFAULT_PORT)),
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

impl LocationProvider for NmeaUdpLocationProvider {
    fn configure_endpoints(&self, endpoints: &LocationEndpoints) {
        let changed = {
            let mut port = self
                .port
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if *port == endpoints.radio_port {
                false
            } else {
                *port = endpoints.radio_port;
                true
            }
        };
        if changed {
            self.restart_if_running();
        }
    }

    fn apply_settings(&self, _: LocationSettings) {}

    fn start_updates(&self) -> Result<(), String> {
        let dispatcher = self.dispatcher.clone();
        let port = *self
            .port
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        self.worker.start("felrax-nmea-udp", move |stop_rx| {
            run_nmea_udp(dispatcher, port, stop_rx);
        })
    }

    fn stop_updates(&self) -> Result<(), String> {
        self.worker.stop()
    }
}

pub(crate) fn run_nmea_udp(dispatcher: DispatcherHandle, port: u16, stop_rx: mpsc::Receiver<()>) {
    let port = if port == 0 { DEFAULT_PORT } else { port };
    let mut last_bind_error = None;
    let mut last_bind_report = None;
    let socket = loop {
        if matches!(
            stop_rx.try_recv(),
            Ok(()) | Err(mpsc::TryRecvError::Disconnected)
        ) {
            dispatcher.dispatch(DispatcherEvent::LocationStatus(LocationStatus::now(
                LocationProviderKind::Nmea,
                LocationFixState::Disabled,
                false,
            )));
            return;
        }

        match UdpSocket::bind(("0.0.0.0", port)) {
            Ok(socket) => break socket,
            Err(error) => {
                let message = if error.kind() == std::io::ErrorKind::AddrInUse {
                    "Port busy · close app"
                } else {
                    "Can't open UDP port"
                };
                let should_report = last_bind_error.as_deref() != Some(message)
                    || last_bind_report
                        .is_none_or(|last_report: Instant| last_report.elapsed() >= PACKET_TIMEOUT);
                if should_report {
                    log::error!("Failed to bind NMEA UDP port {port}: {error}; retrying");
                    let mut status = LocationStatus::now(
                        LocationProviderKind::Nmea,
                        LocationFixState::Unavailable,
                        false,
                    );
                    status.error = Some(message.to_owned());
                    dispatcher.dispatch(DispatcherEvent::LocationStatus(status));
                    last_bind_error = Some(message.to_owned());
                    last_bind_report = Some(Instant::now());
                }

                match stop_rx.recv_timeout(BIND_RETRY_INTERVAL) {
                    Ok(()) | Err(mpsc::RecvTimeoutError::Disconnected) => {
                        dispatcher.dispatch(DispatcherEvent::LocationStatus(LocationStatus::now(
                            LocationProviderKind::Nmea,
                            LocationFixState::Disabled,
                            false,
                        )));
                        return;
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                }
            }
        }
    };
    if let Err(error) = socket.set_read_timeout(Some(Duration::from_secs(1))) {
        log::warn!("Unable to set radio GNSS UDP timeout: {error}");
    }
    log::info!("Listening for NMEA UDP on port {port}");
    dispatcher.dispatch(DispatcherEvent::LocationStatus(LocationStatus::now(
        LocationProviderKind::Nmea,
        LocationFixState::Searching,
        true,
    )));

    let mut buffer = [0_u8; 8192];
    let mut nmea = NmeaState::default();
    let mut last_fix = Instant::now();
    let mut unavailable = false;
    let mut received_datagrams = 0_u64;
    let mut received_sentences = 0_u64;
    let mut supported_sentences = 0_u64;
    let mut parsed_fixes = 0_u64;
    let mut invalid_payloads = 0_u64;
    let mut last_sentence_type = "none".to_owned();
    let mut last_report = Instant::now();
    let mut last_status_error = None;

    loop {
        if matches!(
            stop_rx.try_recv(),
            Ok(()) | Err(mpsc::TryRecvError::Disconnected)
        ) {
            break;
        }

        match socket.recv_from(&mut buffer) {
            Ok((size, source)) => {
                received_datagrams += 1;
                if received_datagrams == 1 {
                    log::info!("First NMEA UDP datagram received peer={source} bytes={size}");
                }
                let Ok(payload) = std::str::from_utf8(&buffer[..size]) else {
                    invalid_payloads += 1;
                    continue;
                };
                for sentence in payload.split(['\r', '\n']) {
                    let sentence = sentence.trim();
                    if sentence.is_empty() {
                        continue;
                    }
                    received_sentences += 1;
                    last_sentence_type = sentence
                        .strip_prefix('$')
                        .unwrap_or(sentence)
                        .split([',', '*'])
                        .next()
                        .unwrap_or("unknown")
                        .chars()
                        .filter(char::is_ascii_alphanumeric)
                        .take(8)
                        .collect();
                    if last_sentence_type.ends_with("GGA") || last_sentence_type.ends_with("RMC") {
                        supported_sentences += 1;
                    }
                    if let Some(location) = parse_nmea(sentence, &mut nmea) {
                        parsed_fixes += 1;
                        if parsed_fixes == 1 {
                            log::info!("First NMEA UDP fix parsed datagrams={received_datagrams}");
                        } else if unavailable {
                            log::info!("NMEA UDP fix recovered after packet loss or invalid data");
                        }
                        dispatcher.dispatch(DispatcherEvent::Gps(location));
                        dispatcher.dispatch(DispatcherEvent::LocationStatus(LocationStatus::now(
                            LocationProviderKind::Nmea,
                            LocationFixState::Fix,
                            true,
                        )));
                        last_fix = Instant::now();
                        unavailable = false;
                        last_status_error = None;
                    }
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(error)
                if matches!(
                    error.kind(),
                    std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock
                ) => {}
            Err(error) => {
                log::warn!("NMEA UDP receive failed on port {port}: {error}");
                break;
            }
        }

        if last_fix.elapsed() >= PACKET_TIMEOUT && last_report.elapsed() >= PACKET_TIMEOUT {
            last_report = Instant::now();
            if received_datagrams == 0 {
                log::warn!("NMEA UDP still listening for UDP data port={port} datagrams=0");
                continue;
            }

            let error = if supported_sentences == 0 {
                "No GGA/RMC sentences received".to_owned()
            } else {
                "NMEA received · no valid fix".to_owned()
            };
            log::warn!(
                "NMEA UDP has no valid fix port={port} datagrams={received_datagrams} sentences={received_sentences} gga_rmc={supported_sentences} fixes={parsed_fixes} invalid_payloads={invalid_payloads} last_sentence={last_sentence_type}"
            );
            if !unavailable || last_status_error.as_deref() != Some(error.as_str()) {
                let mut status = LocationStatus::now(
                    LocationProviderKind::Nmea,
                    LocationFixState::Unavailable,
                    true,
                );
                status.error = Some(error.clone());
                dispatcher.dispatch(DispatcherEvent::LocationStatus(status));
                last_status_error = Some(error);
            }
            unavailable = true;
        }
    }

    dispatcher.dispatch(DispatcherEvent::LocationStatus(LocationStatus::now(
        LocationProviderKind::Nmea,
        LocationFixState::Disabled,
        false,
    )));
}
