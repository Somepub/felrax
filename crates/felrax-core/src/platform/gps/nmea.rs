//! NMEA location sentence parsing for GPS providers.

use super::{GpsLocation, GpsOrigin};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Default)]
pub(crate) struct NmeaState {
    latitude: Option<f64>,
    longitude: Option<f64>,
    altitude: Option<f64>,
    speed: Option<f64>,
    heading_deg: Option<f64>,
    accuracy: f64,
    has_fix: bool,
}

pub(crate) fn parse_nmea(line: &str, state: &mut NmeaState) -> Option<GpsLocation> {
    let trimmed = line.trim();
    let sentence = trimmed.strip_prefix('$').unwrap_or(trimmed);
    let sentence = sentence
        .split_once('*')
        .map_or(sentence, |(value, _)| value);
    let mut fields = sentence.split(',');
    let message = fields.next()?;
    let message_type = message.get(message.len().saturating_sub(3)..)?;
    let fields: Vec<_> = fields.collect();

    match message_type {
        "GGA" => parse_gga(&fields, state),
        "RMC" => parse_rmc(&fields, state),
        _ => None,
    }
}

fn parse_gga(fields: &[&str], state: &mut NmeaState) -> Option<GpsLocation> {
    state.latitude = parse_coordinate(fields.get(1)?, fields.get(2)?).or(state.latitude);
    state.longitude = parse_coordinate(fields.get(3)?, fields.get(4)?).or(state.longitude);
    state.has_fix = fields
        .get(5)
        .and_then(|value| value.parse::<u8>().ok())
        .is_some_and(|quality| quality > 0);
    state.accuracy = fields
        .get(7)
        .and_then(|value| value.parse::<f64>().ok())
        .filter(|value| value.is_finite() && *value >= 0.0)
        .map(|hdop| hdop * 5.0)
        .unwrap_or_default();
    state.altitude = fields.get(8).and_then(|value| value.parse().ok());
    if state.has_fix {
        location_from_state(state)
    } else {
        None
    }
}

fn parse_rmc(fields: &[&str], state: &mut NmeaState) -> Option<GpsLocation> {
    state.has_fix = fields.get(1).copied() == Some("A");
    state.latitude = parse_coordinate(fields.get(2)?, fields.get(3)?).or(state.latitude);
    state.longitude = parse_coordinate(fields.get(4)?, fields.get(5)?).or(state.longitude);
    state.speed = fields
        .get(6)
        .and_then(|value| value.parse::<f64>().ok())
        .map(|knots| knots * 0.514444);
    state.heading_deg = fields.get(7).and_then(|value| value.parse().ok());
    if state.has_fix {
        location_from_state(state)
    } else {
        None
    }
}

fn parse_coordinate(value: &str, hemisphere: &str) -> Option<f64> {
    let raw = value.parse::<f64>().ok()?;
    let degrees = (raw / 100.0).floor();
    let minutes = raw - degrees * 100.0;
    if !degrees.is_finite() || !minutes.is_finite() || minutes >= 60.0 {
        return None;
    }
    let coordinate = degrees + minutes / 60.0;
    match hemisphere {
        "S" | "W" => Some(-coordinate),
        "N" | "E" => Some(coordinate),
        _ => None,
    }
}

fn location_from_state(state: &NmeaState) -> Option<GpsLocation> {
    Some(GpsLocation {
        latitude: state.latitude?,
        longitude: state.longitude?,
        accuracy: state.accuracy,
        altitude: state.altitude,
        speed: state.speed,
        heading_deg: state.heading_deg,
        timestamp: SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs(),
        origin: GpsOrigin::Device,
        provider: super::LocationProviderKind::Nmea,
        elapsed_realtime_ns: None,
    })
}
