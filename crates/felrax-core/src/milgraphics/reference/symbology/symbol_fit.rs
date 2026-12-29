use crate::milgraphics::reference::types::{Feature, Line, P};

pub const FIT_SHARE: f64 = 0.8;
const SHRINK_STEPS: usize = 30;
const SHRINK_FACTOR: f64 = 0.9;

pub fn point_in_ring(ring: &[P], [x, y]: P) -> bool {
    let mut inside = false;
    let Some(mut previous) = ring.last().copied() else {
        return false;
    };
    for &[xi, yi] in ring {
        let [xj, yj] = previous;
        if (yi > y) != (yj > y) && x < ((xj - xi) * (y - yi)) / (yj - yi) + xi {
            inside = !inside;
        }
        previous = [xi, yi];
    }
    inside
}

pub fn sample_segments(segments: &[[P; 2]]) -> Line {
    const STEPS: usize = 8;
    segments
        .iter()
        .flat_map(|[a, b]| {
            (0..=STEPS).map(move |i| {
                let t = i as f64 / STEPS as f64;
                [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]
            })
        })
        .collect()
}

pub fn fit_symbol_scale(
    feature: &Feature,
    center: P,
    half_width: f64,
    half_height: f64,
    samples: &[P],
) -> f64 {
    let Some(bounds) = feature.bounds else {
        return 1.0;
    };
    let (width, height) = (bounds.width(), bounds.height());
    if width.is_nan() || width <= 0.0 || height.is_nan() || height <= 0.0 {
        return 1.0;
    }
    let mut scale = FIT_SHARE * (width / (half_width * 2.0)).min(height / (half_height * 2.0));
    let Some(ring) = feature.ring.as_ref().filter(|ring| ring.len() >= 3) else {
        return scale;
    };
    let fits = |s: f64| {
        samples
            .iter()
            .all(|p| point_in_ring(ring, [center[0] + p[0] * s, center[1] + p[1] * s]))
    };
    for _ in 0..SHRINK_STEPS {
        if fits(scale) {
            break;
        }
        scale *= SHRINK_FACTOR;
    }
    scale
}
