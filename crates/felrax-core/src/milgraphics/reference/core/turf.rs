use crate::milgraphics::reference::types::{CannotDraw, Drawn, Line, P};
use std::f64::consts::PI;

const EARTH_RADIUS: f64 = 6_371_008.8;

fn radians(degrees: f64) -> f64 {
    ((degrees % 360.0) * PI) / 180.0
}

fn degrees(radians: f64) -> f64 {
    ((radians % (2.0 * PI)) * 180.0) / PI
}

pub fn bearing(from: P, to: P) -> f64 {
    let lon1 = radians(from[0]);
    let lon2 = radians(to[0]);
    let lat1 = radians(from[1]);
    let lat2 = radians(to[1]);
    let a = (lon2 - lon1).sin() * lat2.cos();
    let b = lat1.cos() * lat2.sin() - lat1.sin() * lat2.cos() * (lon2 - lon1).cos();
    degrees(a.atan2(b))
}

pub fn distance(from: P, to: P) -> f64 {
    let d_lat = radians(to[1] - from[1]);
    let d_lon = radians(to[0] - from[0]);
    let lat1 = radians(from[1]);
    let lat2 = radians(to[1]);
    let a = (d_lat / 2.0).sin().powi(2) + (d_lon / 2.0).sin().powi(2) * lat1.cos() * lat2.cos();
    2.0 * a.sqrt().atan2((1.0 - a).sqrt()) * EARTH_RADIUS
}

pub fn destination(origin: P, meters: f64, bearing: f64) -> P {
    let lon1 = radians(origin[0]);
    let lat1 = radians(origin[1]);
    let course = radians(bearing);
    let arc = meters / EARTH_RADIUS;
    let lat2 = (lat1.sin() * arc.cos() + lat1.cos() * arc.sin() * course.cos()).asin();
    let lon2 =
        lon1 + (course.sin() * arc.sin() * lat1.cos()).atan2(arc.cos() - lat1.sin() * lat2.sin());
    [degrees(lon2), degrees(lat2)]
}

pub fn midpoint(a: P, b: P) -> P {
    destination(a, distance(a, b) / 2.0, bearing(a, b))
}

pub fn length(line: &[P]) -> f64 {
    line.windows(2).map(|pair| distance(pair[0], pair[1])).sum()
}

pub fn along(line: &[P], meters: f64) -> Drawn<P> {
    let last = *line.last().ok_or(CannotDraw)?;
    let mut travelled = 0.0;
    for i in 0..line.len() {
        if meters >= travelled && i == line.len() - 1 {
            break;
        } else if travelled >= meters {
            let overshot = meters - travelled;
            if overshot == 0.0 {
                return Ok(line[i]);
            }
            if i == 0 {
                return Err(CannotDraw);
            }
            let direction = bearing(line[i], line[i - 1]) - 180.0;
            return Ok(destination(line[i], overshot, direction));
        } else if i + 1 < line.len() {
            travelled += distance(line[i], line[i + 1]);
        } else {
            return Err(CannotDraw);
        }
    }
    Ok(last)
}

fn line_string(line: Line) -> Drawn<Line> {
    if line.len() < 2 {
        Err(CannotDraw)
    } else {
        Ok(line)
    }
}

pub fn line_slice_along(line: &[P], start: f64, stop: f64) -> Drawn<Line> {
    let last = *line.last().ok_or(CannotDraw)?;
    let mut slice = Vec::new();
    let mut travelled = 0.0;
    for i in 0..line.len() {
        if start >= travelled && i == line.len() - 1 {
            break;
        } else if travelled > start && slice.is_empty() {
            if i == 0 {
                return Err(CannotDraw);
            }
            let direction = bearing(line[i], line[i - 1]) - 180.0;
            slice.push(destination(line[i], start - travelled, direction));
        }
        if travelled >= stop {
            let overshot = stop - travelled;
            if overshot == 0.0 {
                slice.push(line[i]);
                return line_string(slice);
            }
            if i == 0 {
                return Err(CannotDraw);
            }
            let direction = bearing(line[i], line[i - 1]) - 180.0;
            slice.push(destination(line[i], overshot, direction));
            return line_string(slice);
        }
        if travelled >= start {
            slice.push(line[i]);
        }
        if i == line.len() - 1 {
            return line_string(slice);
        }
        travelled += distance(line[i], line[i + 1]);
    }
    if travelled < start {
        return Err(CannotDraw);
    }
    Ok(vec![last, last])
}

pub fn circle(center: P, radius: f64, steps: usize) -> Line {
    let mut ring: Line = (0..steps)
        .map(|i| destination(center, radius, (i as f64 * -360.0) / steps as f64))
        .collect();
    ring.push(ring[0]);
    ring
}

fn full_angle(alpha: f64) -> f64 {
    let beta = alpha % 360.0;
    if beta < 0.0 { beta + 360.0 } else { beta }
}

pub fn line_arc(center: P, radius: f64, bearing1: f64, bearing2: f64, steps: usize) -> Line {
    let start = full_angle(bearing1);
    let second = full_angle(bearing2);
    if start == second {
        return circle(center, radius, steps);
    }
    let end = if start < second {
        second
    } else {
        second + 360.0
    };
    let step = (end - start) / steps as f64;
    (0..=steps)
        .map(|i| {
            let alpha = if i == steps {
                end
            } else {
                start + i as f64 * step
            };
            destination(center, radius, alpha)
        })
        .collect()
}

pub fn centroid(rings: &[Line]) -> P {
    let mut sum = [0.0, 0.0];
    let mut count = 0.0;
    for ring in rings {
        for point in &ring[..ring.len().saturating_sub(1)] {
            sum[0] += point[0];
            sum[1] += point[1];
            count += 1.0;
        }
    }
    [sum[0] / count, sum[1] / count]
}

pub fn boolean_point_in_polygon([x, y]: P, rings: &[Line]) -> bool {
    let mut crossings = 0;
    for ring in rings {
        let Some(&first) = ring.first() else { continue };
        let (mut u1, mut v1) = (first[0] - x, first[1] - y);
        for next in ring.iter().skip(1) {
            let (u2, v2) = (next[0] - x, next[1] - y);
            if v1 == 0.0 && v2 == 0.0 {
                if (u2 <= 0.0 && u1 >= 0.0) || (u1 <= 0.0 && u2 >= 0.0) {
                    return true;
                }
            } else if (v2 >= 0.0 && v1 <= 0.0) || (v2 <= 0.0 && v1 >= 0.0) {
                let f = u2 * v1 - u1 * v2;
                if f == 0.0 {
                    return true;
                }
                if (f > 0.0 && v2 > 0.0 && v1 <= 0.0) || (f < 0.0 && v2 <= 0.0 && v1 > 0.0) {
                    crossings += 1;
                }
            }
            (u1, v1) = (u2, v2);
        }
    }
    crossings % 2 == 1
}

pub fn point_on_polygon(rings: &[Line]) -> P {
    let mut min = [f64::INFINITY; 2];
    let mut max = [f64::NEG_INFINITY; 2];
    for point in rings.iter().flatten() {
        for axis in 0..2 {
            min[axis] = min[axis].min(point[axis]);
            max[axis] = max[axis].max(point[axis]);
        }
    }
    let center = [(min[0] + max[0]) / 2.0, (min[1] + max[1]) / 2.0];
    if boolean_point_in_polygon(center, rings) {
        return center;
    }
    let mut best = center;
    let mut nearest = f64::INFINITY;
    for &point in rings.iter().flatten() {
        let reach = distance(center, point);
        if reach < nearest {
            nearest = reach;
            best = point;
        }
    }
    best
}
