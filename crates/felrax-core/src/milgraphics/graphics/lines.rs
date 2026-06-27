use crate::milgraphics::draw::*;
use crate::milgraphics::{BBox, Cp, MilGraphicOptions};
use std::fmt::Write as _;

fn end_ticks(pts: &[Cp], label: &str, opts: &MilGraphicOptions, out: &mut String, bbox: &mut BBox) {
    let perp_len = opts.stroke_width * 4.0;
    let overall_angle = pts[0].angle_to(&pts[pts.len() - 1]);
    for &p in &[pts[0], pts[pts.len() - 1]] {
        let angle = overall_angle + std::f64::consts::FRAC_PI_2;
        let a = p.offset(angle, perp_len);
        let b = p.offset(angle + std::f64::consts::PI, perp_len);
        let _ = write!(
            out,
            "<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" \
             stroke=\"{}\" stroke-width=\"{}\"/>",
            a.x, a.y, b.x, b.y, opts.stroke, opts.stroke_width
        );
        bbox.expand(a.x, a.y);
        bbox.expand(b.x, b.y);
        if !label.is_empty() {
            emit_label(out, p.x, p.y - perp_len - 4.0, label, opts);
            bbox.expand(p.x, p.y - perp_len - opts.font_size);
        }
    }
}

pub fn phase_line(pts: &[Cp], opts: &MilGraphicOptions, out: &mut String, bbox: &mut BBox) {
    if pts.len() < 2 {
        return;
    }
    emit_path_stroked(out, &polyline_d(pts), opts);
    bbox.expand_pts(pts);
    end_ticks(pts, opts.label.as_deref().unwrap_or("PL"), opts, out, bbox);
}

pub fn flot(pts: &[Cp], opts: &MilGraphicOptions, out: &mut String, bbox: &mut BBox) {
    if pts.len() < 2 {
        return;
    }
    emit_path_stroked(out, &polyline_d(pts), opts);
    bbox.expand_pts(pts);
    let spacing = (opts.stroke_width * 6.0).max(30.0);
    let total = line_length(pts);
    let mut dist = spacing / 2.0;
    while dist < total {
        if let Some((pos, angle)) = point_along_line(pts, dist) {
            let tip = pos.offset(angle - std::f64::consts::FRAC_PI_2, spacing * 0.4);
            let bl = pos.offset(angle + std::f64::consts::PI, spacing * 0.2);
            let br = pos.offset(angle, spacing * 0.2);
            let _ = write!(
                out,
                "<path d=\"M {},{} L {},{} L {},{} Z\" fill=\"{}\" stroke=\"{}\" stroke-width=\"{}\"/>",
                tip.x,
                tip.y,
                bl.x,
                bl.y,
                br.x,
                br.y,
                opts.stroke,
                opts.stroke,
                opts.stroke_width * 0.5
            );
            bbox.expand(tip.x, tip.y);
        }
        dist += spacing;
    }
    end_ticks(
        pts,
        opts.label.as_deref().unwrap_or("FLOT"),
        opts,
        out,
        bbox,
    );
}

pub fn line_of_contact(pts: &[Cp], opts: &MilGraphicOptions, out: &mut String, bbox: &mut BBox) {
    if pts.len() < 2 {
        return;
    }
    let off = opts.stroke_width * 3.0;
    let upper = offset_polyline(pts, -off);
    let lower = offset_polyline(pts, off);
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
    end_ticks(pts, opts.label.as_deref().unwrap_or("FCL"), opts, out, bbox);
}

pub fn limit_of_advance(pts: &[Cp], opts: &MilGraphicOptions, out: &mut String, bbox: &mut BBox) {
    if pts.len() < 2 {
        return;
    }
    emit_path_stroked(out, &polyline_d(pts), opts);
    bbox.expand_pts(pts);
    end_ticks(pts, opts.label.as_deref().unwrap_or("LOA"), opts, out, bbox);
}

pub fn line_of_departure(pts: &[Cp], opts: &MilGraphicOptions, out: &mut String, bbox: &mut BBox) {
    if pts.len() < 2 {
        return;
    }
    let mut dashed = opts.clone();
    dashed.dasharray = "12,6".into();
    emit_path_stroked(out, &polyline_d(pts), &dashed);
    bbox.expand_pts(pts);
    end_ticks(pts, opts.label.as_deref().unwrap_or("LD"), opts, out, bbox);
}

pub fn axis_of_advance(pts: &[Cp], opts: &MilGraphicOptions, out: &mut String, bbox: &mut BBox) {
    if pts.len() < 2 {
        return;
    }
    arrow_line(pts, opts, out, bbox);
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
    arrow_line(pts, opts, out, bbox);
}

pub fn boundary(pts: &[Cp], opts: &MilGraphicOptions, out: &mut String, bbox: &mut BBox) {
    if pts.len() < 2 {
        return;
    }
    let mut bdy = opts.clone();
    bdy.dasharray = "1,12,8,12".into();
    emit_path_stroked(out, &polyline_d(pts), &bdy);
    bbox.expand_pts(pts);
    end_ticks(pts, opts.label.as_deref().unwrap_or("BDY"), opts, out, bbox);
}
