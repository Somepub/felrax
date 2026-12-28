//! Point placement tools for military graphic geometry.

use crate::milgraphics::draw::{emit_circle, emit_label, emit_path_stroked, polyline_d};
use crate::milgraphics::{BBox, Cp, MilGraphicOptions};
use std::fmt::Write as _;

// Felrax task symbols share the same vector renderer and catalog as other point graphics.
fn task_point(
    pts: &[Cp],
    opts: &MilGraphicOptions,
    out: &mut String,
    bbox: &mut BBox,
    paths: &[&[(f64, f64)]],
) {
    let Some(&center) = pts.first() else { return };
    let radius = pts.get(1).map_or(20.0, |p| center.dist(p)).max(0.001);
    for path in paths {
        let points = path
            .iter()
            .map(|&(x, y)| Cp::new(center.x + x * radius, center.y + y * radius))
            .collect::<Vec<_>>();
        emit_path_stroked(out, &polyline_d(&points), opts);
    }
    bbox.expand(center.x - radius, center.y - radius);
    bbox.expand(center.x + radius, center.y + radius);
    if let Some(label) = &opts.label {
        emit_label(out, center.x, center.y - radius - 4.0, label, opts);
    }
}

pub fn survey_point(pts: &[Cp], opts: &MilGraphicOptions, out: &mut String, bbox: &mut BBox) {
    task_point(
        pts,
        opts,
        out,
        bbox,
        &[
            &[
                (-1., -0.65),
                (-0.35, -1.),
                (0.35, -0.65),
                (1., -1.),
                (1., 0.65),
                (0.35, 1.),
                (-0.35, 0.65),
                (-1., 1.),
                (-1., -0.65),
            ],
            &[(-0.35, -1.), (-0.35, 0.65)],
            &[(0.35, -0.65), (0.35, 1.)],
        ],
    );
}

pub fn delivery_point(pts: &[Cp], opts: &MilGraphicOptions, out: &mut String, bbox: &mut BBox) {
    task_point(
        pts,
        opts,
        out,
        bbox,
        &[
            &[
                (-1., -0.5),
                (0., -1.),
                (1., -0.5),
                (1., 0.5),
                (0., 1.),
                (-1., 0.5),
                (-1., -0.5),
                (0., 0.),
                (1., -0.5),
            ],
            &[(0., 0.), (0., 1.)],
        ],
    );
}

pub fn inspection_point(pts: &[Cp], opts: &MilGraphicOptions, out: &mut String, bbox: &mut BBox) {
    task_point(
        pts,
        opts,
        out,
        bbox,
        &[
            &[
                (-0.75, -1.),
                (0.75, -1.),
                (0.75, 1.),
                (-0.75, 1.),
                (-0.75, -1.),
            ],
            &[(-0.45, -0.2), (-0.15, 0.15), (0.45, -0.55)],
            &[(-0.45, 0.55), (0.45, 0.55)],
        ],
    );
}

pub fn emergency_point(pts: &[Cp], opts: &MilGraphicOptions, out: &mut String, bbox: &mut BBox) {
    task_point(
        pts,
        opts,
        out,
        bbox,
        &[
            &[(0., -1.), (1., 0.85), (-1., 0.85), (0., -1.)],
            &[(0., -0.4), (0., 0.2)],
            &[(0., 0.42), (0., 0.58)],
        ],
    );
}

pub fn target(pts: &[Cp], opts: &MilGraphicOptions, out: &mut String, bbox: &mut BBox) {
    if pts.is_empty() {
        return;
    }
    let p = pts[0];
    let r = if pts.len() >= 2 {
        p.dist(&pts[1])
    } else {
        20.0
    };
    emit_circle(out, p.x, p.y, r, opts);
    let _ = write!(
        out,
        "<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"{}\" stroke-width=\"{}\"/>",
        p.x - r,
        p.y,
        p.x + r,
        p.y,
        opts.stroke,
        opts.stroke_width
    );
    let _ = write!(
        out,
        "<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"{}\" stroke-width=\"{}\"/>",
        p.x,
        p.y - r,
        p.x,
        p.y + r,
        opts.stroke,
        opts.stroke_width
    );
    bbox.expand(p.x - r, p.y - r);
    bbox.expand(p.x + r, p.y + r);
    if let Some(ref lbl) = opts.label {
        emit_label(out, p.x, p.y - r - 4.0, lbl, opts);
        bbox.expand(p.x, p.y - r - opts.font_size);
    }
}

pub fn point_of_interest(pts: &[Cp], opts: &MilGraphicOptions, out: &mut String, bbox: &mut BBox) {
    if pts.is_empty() {
        return;
    }
    let p = pts[0];
    let r = if pts.len() >= 2 {
        p.dist(&pts[1])
    } else {
        15.0
    };
    let d = format!(
        "M {},{} L {},{} L {},{} L {},{} Z",
        p.x,
        p.y - r,
        p.x + r,
        p.y,
        p.x,
        p.y + r,
        p.x - r,
        p.y
    );
    let _ = write!(
        out,
        "<path d=\"{d}\" fill=\"none\" stroke=\"{}\" stroke-width=\"{}\"/>",
        opts.stroke, opts.stroke_width
    );
    bbox.expand(p.x - r, p.y - r);
    bbox.expand(p.x + r, p.y + r);
    if let Some(ref lbl) = opts.label {
        emit_label(out, p.x, p.y - r - 4.0, lbl, opts);
    }
}

pub fn cbrn_point(pts: &[Cp], opts: &MilGraphicOptions, out: &mut String, bbox: &mut BBox) {
    if pts.is_empty() {
        return;
    }
    let p = pts[0];
    let r = if pts.len() >= 2 {
        p.dist(&pts[1])
    } else {
        20.0
    };
    emit_circle(out, p.x, p.y, r, opts);
    for i in 0..6 {
        let angle = (i as f64) * std::f64::consts::PI / 3.0;
        let end = p.offset(angle, r);
        let _ = write!(
            out,
            "<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"{}\" stroke-width=\"{}\"/>",
            p.x, p.y, end.x, end.y, opts.stroke, opts.stroke_width
        );
        bbox.expand(end.x, end.y);
    }
    bbox.expand(p.x - r, p.y - r);
    bbox.expand(p.x + r, p.y + r);
    if let Some(ref lbl) = opts.label {
        emit_label(out, p.x, p.y - r - 4.0, lbl, opts);
    }
}
