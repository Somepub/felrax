//! Coordinate conversion for Felrax core.

use crate::profile::CoordinateFormat;
use geoconvert::LatLon;

pub fn format_coordinates(format: CoordinateFormat, latitude: f64, longitude: f64) -> String {
    match format {
        CoordinateFormat::DecimalDegrees => format!("{latitude:.6}, {longitude:.6}"),
        CoordinateFormat::DegreesMinutes => format_dms(latitude, longitude),
        CoordinateFormat::Mgrs => format_mgrs(latitude, longitude)
            .unwrap_or_else(|| format!("{latitude:.6}, {longitude:.6}")),
        CoordinateFormat::Utm => format_utm(latitude, longitude),
    }
}

fn format_dms(latitude: f64, longitude: f64) -> String {
    fn one(value: f64, positive: char, negative: char) -> String {
        let hemisphere = if value < 0.0 { negative } else { positive };
        let value = value.abs();
        let degrees = value.floor();
        let minutes_full = (value - degrees) * 60.0;
        let minutes = minutes_full.floor();
        let seconds = (minutes_full - minutes) * 60.0;
        format!("{degrees:.0}°{minutes:02.0}'{seconds:04.1}\"{hemisphere}")
    }
    format!("{}, {}", one(latitude, 'N', 'S'), one(longitude, 'E', 'W'))
}

fn format_utm(latitude: f64, longitude: f64) -> String {
    let zone = (((longitude + 180.0) / 6.0).floor() as i32 + 1).clamp(1, 60);
    let a = 6_378_137.0;
    let ecc_sq = 0.006_694_38;
    let ecc_prime_sq = ecc_sq / (1.0 - ecc_sq);
    let k0 = 0.9996;
    let lat_rad = latitude.to_radians();
    let lon_rad = longitude.to_radians();
    let lon_origin = ((zone as f64 - 1.0) * 6.0 - 180.0 + 3.0).to_radians();
    let sin_lat = lat_rad.sin();
    let cos_lat = lat_rad.cos();
    let tan_lat = lat_rad.tan();
    let n = a / (1.0 - ecc_sq * sin_lat * sin_lat).sqrt();
    let t = tan_lat * tan_lat;
    let c = ecc_prime_sq * cos_lat * cos_lat;
    let aa = cos_lat * (lon_rad - lon_origin);
    let m = a
        * ((1.0 - ecc_sq / 4.0 - 3.0 * ecc_sq.powi(2) / 64.0 - 5.0 * ecc_sq.powi(3) / 256.0)
            * lat_rad
            - (3.0 * ecc_sq / 8.0 + 3.0 * ecc_sq.powi(2) / 32.0 + 45.0 * ecc_sq.powi(3) / 1024.0)
                * (2.0 * lat_rad).sin()
            + (15.0 * ecc_sq.powi(2) / 256.0 + 45.0 * ecc_sq.powi(3) / 1024.0)
                * (4.0 * lat_rad).sin()
            - (35.0 * ecc_sq.powi(3) / 3072.0) * (6.0 * lat_rad).sin());
    let east = k0
        * n
        * (aa
            + (1.0 - t + c) * aa.powi(3) / 6.0
            + (5.0 - 18.0 * t + t * t + 72.0 * c - 58.0 * ecc_prime_sq) * aa.powi(5) / 120.0)
        + 500_000.0;
    let mut north = k0
        * (m + n
            * tan_lat
            * (aa.powi(2) / 2.0
                + (5.0 - t + 9.0 * c + 4.0 * c * c) * aa.powi(4) / 24.0
                + (61.0 - 58.0 * t + t * t + 600.0 * c - 330.0 * ecc_prime_sq) * aa.powi(6)
                    / 720.0));
    if latitude < 0.0 {
        north += 10_000_000.0;
    }
    format!(
        "{}{} {:.0}E · {:.0}N",
        zone,
        if latitude >= 0.0 { 'N' } else { 'S' },
        east.abs().round(),
        north.abs().round()
    )
}

pub fn format_mgrs(latitude: f64, longitude: f64) -> Option<String> {
    let compact = LatLon::create(latitude, longitude)
        .ok()?
        .to_mgrs(5)
        .to_string();
    Some(space_mgrs(&compact))
}

fn space_mgrs(compact: &str) -> String {
    let zone_digits = compact
        .bytes()
        .take_while(|byte| byte.is_ascii_digit())
        .count();
    let grid_end = (zone_digits + 3).min(compact.len());
    let digits = &compact[grid_end..];
    if zone_digits == 0 || !digits.len().is_multiple_of(2) {
        return compact.to_owned();
    }
    let half = digits.len() / 2;
    format!(
        "{} {} {} {}",
        &compact[..zone_digits + 1],
        &compact[zone_digits + 1..grid_end],
        &digits[..half],
        &digits[half..]
    )
}

#[cfg(test)]
mod tests {
    use super::{CoordinateFormat, format_coordinates};
    #[test]
    fn formats_decimal_degrees() {
        assert_eq!(
            format_coordinates(CoordinateFormat::DecimalDegrees, 59.437, 24.7536),
            "59.437000, 24.753600"
        );
    }

    #[test]
    fn formats_mgrs_in_readable_groups() {
        let value = format_coordinates(CoordinateFormat::Mgrs, 59.437, 24.7536);
        let groups = value.split_whitespace().collect::<Vec<_>>();
        assert_eq!(groups.len(), 4);
        assert_eq!(groups[2].len(), 5);
        assert_eq!(groups[3].len(), 5);
    }
}
