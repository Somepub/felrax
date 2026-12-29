pub fn sign(value: f64) -> f64 {
    if value > 0.0 {
        1.0
    } else if value < 0.0 {
        -1.0
    } else {
        value
    }
}

pub fn sign_or(value: f64, fallback: f64) -> f64 {
    let sign = sign(value);
    if sign == 0.0 || sign.is_nan() {
        fallback
    } else {
        sign
    }
}

pub fn round(value: f64) -> f64 {
    (value + 0.5).floor()
}

pub fn hypot(x: f64, y: f64) -> f64 {
    x.hypot(y)
}

pub fn truthy_or(value: Option<f64>, fallback: f64) -> f64 {
    match value {
        Some(value) if value != 0.0 && !value.is_nan() => value,
        _ => fallback,
    }
}
