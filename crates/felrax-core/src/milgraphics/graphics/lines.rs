use crate::milgraphics::draw::*;
use crate::milgraphics::{BBox, Cp, MilGraphicOptions};
fn endpoint_labels(
    pts: &[Cp],
    label: &str,
    opts: &MilGraphicOptions,
    out: &mut String,
    bbox: &mut BBox,
) {
    for &p in &[pts[0], pts[pts.len() - 1]] {
        if !label.is_empty() {
            emit_label(out, p.x, p.y, label, opts);
            bbox.expand(p.x, p.y);
        }
    }
}

pub fn phase_line(pts: &[Cp], opts: &MilGraphicOptions, out: &mut String, bbox: &mut BBox) {
    if pts.len() < 2 {
        return;
    }
    emit_path_stroked(out, &polyline_d(pts), opts);
    bbox.expand_pts(pts);
    endpoint_labels(pts, opts.label.as_deref().unwrap_or("PL"), opts, out, bbox);
}

pub fn flot(pts: &[Cp], opts: &MilGraphicOptions, out: &mut String, bbox: &mut BBox) {
    if pts.len() < 2 {
        return;
    }
    let wave = semicircle_wave(
        pts,
        opts.stroke_width * 3.75,
        opts.stroke_width * 2.0,
        false,
    );
    emit_path_stroked(out, &polyline_d(&wave), opts);
    bbox.expand_pts(&wave);
}

pub fn line_of_contact(pts: &[Cp], opts: &MilGraphicOptions, out: &mut String, bbox: &mut BBox) {
    if pts.len() < 2 {
        return;
    }
    let amplitude = opts.stroke_width * 2.0;
    let off = amplitude * 2.0;
    let upper = offset_polyline(pts, -off);
    let lower = offset_polyline(pts, off);
    let upper = semicircle_wave(&upper, opts.stroke_width * 3.75, amplitude, true);
    let lower = semicircle_wave(&lower, opts.stroke_width * 3.75, amplitude, false);
    emit_path_stroked(out, &polyline_d(&upper), opts);
    emit_path_stroked(out, &polyline_d(&lower), opts);
    bbox.expand_pts(pts);
    bbox.expand_pts(&upper);
    bbox.expand_pts(&lower);
}

pub fn final_coord_line(pts: &[Cp], opts: &MilGraphicOptions, out: &mut String, bbox: &mut BBox) {
    if pts.len() < 2 {
        return;
    }
    emit_path_stroked(out, &polyline_d(pts), opts);
    bbox.expand_pts(pts);
    endpoint_labels(pts, opts.label.as_deref().unwrap_or("FCL"), opts, out, bbox);
}

pub fn limit_of_advance(pts: &[Cp], opts: &MilGraphicOptions, out: &mut String, bbox: &mut BBox) {
    if pts.len() < 2 {
        return;
    }
    emit_path_stroked(out, &polyline_d(pts), opts);
    bbox.expand_pts(pts);
    endpoint_labels(pts, opts.label.as_deref().unwrap_or("LOA"), opts, out, bbox);
}

pub fn line_of_departure(pts: &[Cp], opts: &MilGraphicOptions, out: &mut String, bbox: &mut BBox) {
    if pts.len() < 2 {
        return;
    }
    let mut dashed = opts.clone();
    dashed.dasharray = "12,6".into();
    emit_path_stroked(out, &polyline_d(pts), &dashed);
    bbox.expand_pts(pts);
    endpoint_labels(pts, opts.label.as_deref().unwrap_or("LD"), opts, out, bbox);
}

pub fn axis_of_advance(pts: &[Cp], opts: &MilGraphicOptions, out: &mut String, bbox: &mut BBox) {
    if pts.len() < 2 {
        return;
    }
    let radius = opts.stroke_width * 5.0;
    let depth = radius * 3.0;
    let n = pts.len();
    let angle = pts[n - 2].angle_to(&pts[n - 1]);
    let tip = pts[n - 1];
    let body_end = tip.offset(angle + std::f64::consts::PI, depth);
    let mut centerline = pts.to_vec();
    centerline[n - 1] = body_end;

    let left = offset_polyline(&centerline, radius);
    let mut right = offset_polyline(&centerline, -radius);
    emit_path_stroked(out, &polyline_d(&left), opts);
    right.reverse();
    emit_path_stroked(out, &polyline_d(&right), opts);

    let left_base = body_end.offset(angle + std::f64::consts::FRAC_PI_2, radius);
    let right_base = body_end.offset(angle - std::f64::consts::FRAC_PI_2, radius);
    let left_wing = body_end
        .offset(angle + std::f64::consts::PI, radius)
        .offset(angle + std::f64::consts::FRAC_PI_2, radius * 2.2);
    let right_wing = body_end
        .offset(angle + std::f64::consts::PI, radius)
        .offset(angle - std::f64::consts::FRAC_PI_2, radius * 2.2);
    let head = [left_base, left_wing, tip, right_wing, right_base];
    emit_path_stroked(out, &polyline_d(&head), opts);

    bbox.expand_pts(&left);
    bbox.expand_pts(&right);
    bbox.expand_pts(&head);
    if let Some(ref lbl) = opts.label {
        let mid = pts[pts.len() / 2];
        emit_label(out, mid.x, mid.y - opts.stroke_width * 2.0, lbl, opts);
    }
}

pub fn direction_of_attack(
    pts: &[Cp],
    opts: &MilGraphicOptions,
    out: &mut String,
    bbox: &mut BBox,
) {
    if pts.len() < 2 {
        return;
    }
    emit_path_stroked(out, &polyline_d(pts), opts);
    let n = pts.len();
    let tip = pts[n - 1];
    let angle = pts[n - 2].angle_to(&tip);
    let depth = opts.stroke_width * 8.0;
    let half_width = opts.stroke_width * 5.0;
    let base = tip.offset(angle + std::f64::consts::PI, depth);
    let left = base.offset(angle + std::f64::consts::FRAC_PI_2, half_width);
    let right = base.offset(angle - std::f64::consts::FRAC_PI_2, half_width);
    emit_path_stroked(out, &polyline_d(&[left, tip, right]), opts);
    bbox.expand_pts(pts);
    bbox.expand_pts(&[left, right]);
}

pub fn boundary(pts: &[Cp], opts: &MilGraphicOptions, out: &mut String, bbox: &mut BBox) {
    if pts.len() < 2 {
        return;
    }
    let mut bdy = opts.clone();
    bdy.dasharray = "1,12,8,12".into();
    emit_path_stroked(out, &polyline_d(pts), &bdy);
    bbox.expand_pts(pts);
    endpoint_labels(pts, opts.label.as_deref().unwrap_or("BDY"), opts, out, bbox);
}

fn semicircle_wave(pts: &[Cp], target_wavelength: f64, amplitude: f64, flip: bool) -> Vec<Cp> {
    const ARC_STEPS: usize = 12;

    let total = line_length(pts);
    if total <= f64::EPSILON {
        return pts.to_vec();
    }
    let waves = (total / target_wavelength.max(1.0)).round().max(1.0) as usize;
    let wavelength = total / waves as f64;
    let mut result = Vec::with_capacity(waves * ARC_STEPS + 1);

    for wave in 0..waves {
        let start_distance = wave as f64 * wavelength;
        for step in 0..ARC_STEPS {
            let t = step as f64 / ARC_STEPS as f64;
            let distance = start_distance + wavelength * t;
            let Some((base, angle)) = point_along_line(pts, distance) else {
                continue;
            };
            let side = if flip { 1.0 } else { -1.0 };
            result.push(base.offset(
                angle + std::f64::consts::FRAC_PI_2 * side,
                (std::f64::consts::PI * t).sin() * amplitude,
            ));
        }
    }
    result.push(*pts.last().expect("at least two points"));
    result
}
