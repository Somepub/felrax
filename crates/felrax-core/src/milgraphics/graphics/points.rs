//! Point placement tools for military graphic geometry.

use crate::milgraphics::draw::{emit_circle, emit_label};
use crate::milgraphics::{BBox, Cp, MilGraphicOptions};
use std::fmt::Write as _;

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
