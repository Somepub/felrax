use super::{LocationFixState, LocationProviderKind, LocationStatus};
use crate::dispatcher::{DispatcherEvent, DispatcherHandle};
use std::{
    net::UdpSocket,
    sync::mpsc,
    time::{Duration, Instant},
};

const DEFAULT_PORT: u16 = 4349;
const PACKET_TIMEOUT: Duration = Duration::from_secs(15);

pub(crate) fn run_radio(dispatcher: DispatcherHandle, port: u16, stop_rx: mpsc::Receiver<()>) {
    let port = if port == 0 { DEFAULT_PORT } else { port };
    let socket = match UdpSocket::bind(("0.0.0.0", port)) {
        Ok(socket) => socket,
        Err(error) => {
            log::error!("Failed to bind radio GNSS UDP port {port}: {error}");
            dispatcher.dispatch(DispatcherEvent::LocationStatus(LocationStatus::now(
                LocationProviderKind::RadioGnss,
                LocationFixState::Unavailable,
                false,
            )));
            return;
        }
    };
    if let Err(error) = socket.set_read_timeout(Some(Duration::from_secs(1))) {
        log::warn!("Unable to set radio GNSS UDP timeout: {error}");
    }
    log::info!("Listening for radio GNSS NMEA on UDP port {port}");
    dispatcher.dispatch(DispatcherEvent::LocationStatus(LocationStatus::now(
        LocationProviderKind::RadioGnss,
        LocationFixState::Searching,
        true,
    )));

    let mut buffer = [0_u8; 8192];
    let mut nmea = super::nmea::NmeaState::default();
    let mut last_fix = Instant::now();
    let mut unavailable = false;

    loop {
        if stop_rx.try_recv().is_ok() {
            break;
        }

        match socket.recv(&mut buffer) {
            Ok(size) => {
                let Ok(payload) = std::str::from_utf8(&buffer[..size]) else {
                    continue;
                };
                for sentence in payload.lines() {
                    if let Some(location) = super::nmea::parse_nmea(sentence, &mut nmea) {
                        dispatcher.dispatch(DispatcherEvent::Gps(location));
                        dispatcher.dispatch(DispatcherEvent::LocationStatus(LocationStatus::now(
                            LocationProviderKind::RadioGnss,
                            LocationFixState::Fix,
                            true,
                        )));
                        last_fix = Instant::now();
                        unavailable = false;
                    }
                }
            }
            Err(error)
                if matches!(
                    error.kind(),
                    std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock
                ) => {}
            Err(error) => {
                log::warn!("Radio GNSS UDP receive failed on port {port}: {error}");
                break;
            }
        }

        if last_fix.elapsed() >= PACKET_TIMEOUT && !unavailable {
            unavailable = true;
            dispatcher.dispatch(DispatcherEvent::LocationStatus(LocationStatus::now(
                LocationProviderKind::RadioGnss,
                LocationFixState::Unavailable,
                false,
            )));
        }
    }

    dispatcher.dispatch(DispatcherEvent::LocationStatus(LocationStatus::now(
        LocationProviderKind::RadioGnss,
        LocationFixState::Disabled,
        false,
    )));
}
