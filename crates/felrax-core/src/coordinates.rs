use crate::profile::CoordinateFormat;
use geoconvert::LatLon;

pub fn format_coordinates(format: CoordinateFormat, latitude: f64, longitude: f64) -> String {
    match format {
        CoordinateFormat::DecimalDegrees => format!("{latitude:.6}, {longitude:.6}"),
        CoordinateFormat::Mgrs => format_mgrs(latitude, longitude)
            .unwrap_or_else(|| format!("{latitude:.6}, {longitude:.6}")),
    }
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
    if zone_digits == 0 || digits.len() % 2 != 0 {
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
    use super::*;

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
