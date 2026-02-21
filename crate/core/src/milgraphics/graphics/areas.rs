use crate::milgraphics::draw::*;
use crate::milgraphics::{BBox, Cp, MilGraphicOptions};
use std::fmt::Write as _;

fn centroid(pts: &[Cp]) -> (f64, f64) {
    let cx = pts.iter().map(|p| p.x).sum::<f64>() / pts.len() as f64;
    let cy = pts.iter().map(|p| p.y).sum::<f64>() / pts.len() as f64;
    (cx, cy)
}

fn labeled_polygon(
    pts: &[Cp],
    label: &str,
    opts: &MilGraphicOptions,
    out: &mut String,
    bbox: &mut BBox,
) {
    polygon(pts, opts, out, bbox);
    if !label.is_empty() {
        let (cx, cy) = centroid(pts);
        emit_label(out, cx, cy, label, opts);
    }
}

fn dashed_labeled_polygon(
    pts: &[Cp],
    label: &str,
    opts: &MilGraphicOptions,
    out: &mut String,
    bbox: &mut BBox,
) {
    let mut d = opts.clone();
    d.dasharray = "8,4".into();
    polygon(pts, &d, out, bbox);
    if !label.is_empty() {
        let (cx, cy) = centroid(pts);
        emit_label(out, cx, cy, label, opts);
    }
}

pub fn assembly_area(pts: &[Cp], opts: &MilGraphicOptions, out: &mut String, bbox: &mut BBox) {
    if pts.len() < 3 {
        return;
    }
    labeled_polygon(pts, opts.label.as_deref().unwrap_or("AA"), opts, out, bbox);
}

pub fn engagement_area(pts: &[Cp], opts: &MilGraphicOptions, out: &mut String, bbox: &mut BBox) {
    if pts.len() < 3 {
        return;
    }
    labeled_polygon(pts, opts.label.as_deref().unwrap_or("EA"), opts, out, bbox);
}

pub fn fortified_area(pts: &[Cp], opts: &MilGraphicOptions, out: &mut String, bbox: &mut BBox) {
    if pts.len() < 3 {
        return;
    }
    polygon(pts, opts, out, bbox);
    let spacing = (opts.stroke_width * 5.0).max(25.0);
    let closed: Vec<Cp> = pts
        .iter()
        .chain(std::iter::once(&pts[0]))
        .copied()
        .collect();
    let total: f64 = closed.windows(2).map(|w| w[0].dist(&w[1])).sum();
    let mut dist = 0.0_f64;
    while dist < total {
        if let Some((pos, angle)) = point_along_line_closed(&closed, dist) {
            let outward = pos.offset(angle + std::f64::consts::FRAC_PI_2, spacing * 0.4);
            let _ = write!(
                out,
                "<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"{}\" stroke-width=\"{}\"/>",
                pos.x, pos.y, outward.x, outward.y, opts.stroke, opts.stroke_width
            );
            bbox.expand(outward.x, outward.y);
        }
        dist += spacing;
    }
    let (cx, cy) = centroid(pts);
    emit_label(out, cx, cy, opts.label.as_deref().unwrap_or("F"), opts);
}

pub fn drop_zone(pts: &[Cp], opts: &MilGraphicOptions, out: &mut String, bbox: &mut BBox) {
    if pts.len() < 3 {
        return;
    }
    dashed_labeled_polygon(pts, opts.label.as_deref().unwrap_or("DZ"), opts, out, bbox);
}

pub fn extraction_zone(pts: &[Cp], opts: &MilGraphicOptions, out: &mut String, bbox: &mut BBox) {
    if pts.len() < 3 {
        return;
    }
    dashed_labeled_polygon(pts, opts.label.as_deref().unwrap_or("EZ"), opts, out, bbox);
}

pub fn landing_zone(pts: &[Cp], opts: &MilGraphicOptions, out: &mut String, bbox: &mut BBox) {
    if pts.len() < 3 {
        return;
    }
    dashed_labeled_polygon(pts, opts.label.as_deref().unwrap_or("LZ"), opts, out, bbox);
}

pub fn pickup_zone(pts: &[Cp], opts: &MilGraphicOptions, out: &mut String, bbox: &mut BBox) {
    if pts.len() < 3 {
        return;
    }
    dashed_labeled_polygon(pts, opts.label.as_deref().unwrap_or("PZ"), opts, out, bbox);
}

pub fn generic_area(pts: &[Cp], opts: &MilGraphicOptions, out: &mut String, bbox: &mut BBox) {
    if pts.len() < 3 {
        return;
    }
    labeled_polygon(pts, opts.label.as_deref().unwrap_or(""), opts, out, bbox);
}

pub fn obstacle_zone(pts: &[Cp], opts: &MilGraphicOptions, out: &mut String, bbox: &mut BBox) {
    if pts.len() < 3 {
        return;
    }
    labeled_polygon(pts, opts.label.as_deref().unwrap_or("OZ"), opts, out, bbox);
}

fn point_along_line_closed(pts: &[Cp], dist: f64) -> Option<(Cp, f64)> {
    let mut rem = dist;
    for w in pts.windows(2) {
        let seg_len = w[0].dist(&w[1]);
        if rem <= seg_len {
            let t = rem / seg_len;
            let pos = w[0].lerp(&w[1], t);
            let angle = w[0].angle_to(&w[1]);
            return Some((pos, angle));
        }
        rem -= seg_len;
    }
    None
}
