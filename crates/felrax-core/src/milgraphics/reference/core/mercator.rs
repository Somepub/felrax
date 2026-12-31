use crate::milgraphics::reference::types::P;
use std::f64::consts::PI;

pub const RADIUS: f64 = 6_378_137.0;
pub const MAX_LATITUDE: f64 = 85.0511287798066;

pub fn mercator_scale(latitude: f64) -> f64 {
    1.0 / ((latitude.clamp(-89.9, 89.9) * PI) / 180.0).cos()
}

pub fn ground_length(projected: f64, latitude: f64) -> f64 {
    projected / mercator_scale(latitude)
}

pub fn projected_length(ground: f64, latitude: f64) -> f64 {
    ground * mercator_scale(latitude)
}

pub fn latitude_from_mercator_y(y: f64) -> f64 {
    (2.0 * (y / RADIUS).exp().atan() - PI / 2.0) * (180.0 / PI)
}

pub fn lon_lat_to_mercator([lon, lat]: P) -> P {
    let clamped = lat.clamp(-MAX_LATITUDE, MAX_LATITUDE);
    [
        ((lon * PI) / 180.0) * RADIUS,
        (PI / 4.0 + ((clamped * PI) / 180.0) / 2.0).tan().ln() * RADIUS,
    ]
}

pub fn mercator_to_lon_lat([x, y]: P) -> P {
    [
        x / RADIUS * 180.0 / PI,
        (y / RADIUS).sinh().atan() * 180.0 / PI,
    ]
}
