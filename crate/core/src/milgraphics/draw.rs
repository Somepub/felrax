use super::{BBox, Cp, MilGraphicOptions};
use std::fmt::Write as _;

fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

pub fn emit_path_stroked(out: &mut String, d: &str, opts: &MilGraphicOptions) {
    let _ = write!(
        out,
        "<path d=\"{}\" fill=\"none\" stroke=\"{}\" stroke-width=\"{}\"",
        esc(d),
        esc(&opts.stroke),
        opts.stroke_width
    );
    if !opts.dasharray.is_empty() {
        let _ = write!(out, " stroke-dasharray=\"{}\"", opts.dasharray);
    }
    out.push_str(" stroke-linecap=\"round\" stroke-linejoin=\"round\"/>");
}

pub fn emit_path(out: &mut String, d: &str, opts: &MilGraphicOptions) {
    let fill = if opts.fill.is_empty() {
        "none".to_string()
    } else {
        esc(&opts.fill)
    };
    let _ = write!(
        out,
        "<path d=\"{}\" fill=\"{}\" fill-opacity=\"{}\" stroke=\"{}\" stroke-width=\"{}\"",
        esc(d),
        fill,
        opts.fill_opacity,
        esc(&opts.stroke),
        opts.stroke_width
    );
    if !opts.dasharray.is_empty() {
        let _ = write!(out, " stroke-dasharray=\"{}\"", opts.dasharray);
    }
    out.push_str(" stroke-linecap=\"round\" stroke-linejoin=\"round\"/>");
}

pub fn emit_circle(out: &mut String, cx: f64, cy: f64, r: f64, opts: &MilGraphicOptions) {
    let _ = write!(
        out,
        "<circle cx=\"{cx}\" cy=\"{cy}\" r=\"{r}\" fill=\"none\" \
         stroke=\"{}\" stroke-width=\"{}\"/>",
        esc(&opts.stroke),
        opts.stroke_width
    );
}

pub fn emit_circle_filled(out: &mut String, cx: f64, cy: f64, r: f64, opts: &MilGraphicOptions) {
    let _ = write!(
        out,
        "<circle cx=\"{cx}\" cy=\"{cy}\" r=\"{r}\" fill=\"{}\" \
         stroke=\"{}\" stroke-width=\"{}\"/>",
        esc(&opts.stroke),
        esc(&opts.stroke),
        opts.stroke_width
    );
}

pub fn emit_label(out: &mut String, x: f64, y: f64, text: &str, opts: &MilGraphicOptions) {
    let _ = write!(
        out,
        "<text x=\"{x}\" y=\"{y}\" text-anchor=\"middle\" \
         font-size=\"{}\" font-family=\"Noto Sans\" font-weight=\"bold\" \
         fill=\"{}\">{}</text>",
        opts.font_size,
        esc(&opts.stroke),
        esc(text)
    );
}

pub fn polyline_d(pts: &[Cp]) -> String {
    if pts.is_empty() {
        return String::new();
    }
    let mut d = String::new();
    for (i, p) in pts.iter().enumerate() {
        if i == 0 {
            let _ = write!(d, "M {},{}", p.x, p.y);
        } else {
            let _ = write!(d, " L {},{}", p.x, p.y);
        }
    }
    d
}

pub fn polygon_d(pts: &[Cp]) -> String {
    if pts.is_empty() {
        return String::new();
    }
    let mut d = polyline_d(pts);
    d.push_str(" Z");
    d
}

pub fn smooth_path_d(pts: &[Cp]) -> String {
    if pts.len() < 3 {
        return polyline_d(pts);
    }
    let mut d = String::new();
    let _ = write!(d, "M {},{}", pts[0].x, pts[0].y);
    for i in 0..pts.len() - 1 {
        let p0 = if i == 0 { pts[0] } else { pts[i - 1] };
        let p1 = pts[i];
        let p2 = pts[i + 1];
        let p3 = if i + 2 < pts.len() {
            pts[i + 2]
        } else {
            pts[i + 1]
        };
        let cp1x = p1.x + (p2.x - p0.x) / 6.0;
        let cp1y = p1.y + (p2.y - p0.y) / 6.0;
        let cp2x = p2.x - (p3.x - p1.x) / 6.0;
        let cp2y = p2.y - (p3.y - p1.y) / 6.0;
        let _ = write!(
            d,
            " C {},{} {},{} {},{}",
            cp1x, cp1y, cp2x, cp2y, p2.x, p2.y
        );
    }
    d
}

pub fn arrowhead_d(tip: Cp, angle: f64, half_w: f64, depth: f64) -> String {
    let base = tip.offset(angle + std::f64::consts::PI, depth);
    let left = base.offset(angle + std::f64::consts::FRAC_PI_2, half_w);
    let right = base.offset(angle - std::f64::consts::FRAC_PI_2, half_w);
    format!(
        "M {},{} L {},{} L {},{} Z",
        tip.x, tip.y, left.x, left.y, right.x, right.y
    )
}

pub fn arrow_filled(out: &mut String, from: Cp, to: Cp, opts: &MilGraphicOptions) {
    let angle = from.angle_to(&to);
    let hw = opts.stroke_width * 3.0;
    let depth = opts.stroke_width * 5.0;
    let d = arrowhead_d(to, angle, hw, depth);
    let _ = write!(
        out,
        "<path d=\"{}\" fill=\"{}\" stroke=\"{}\" stroke-width=\"{}\"/>",
        d,
        esc(&opts.stroke),
        esc(&opts.stroke),
        opts.stroke_width
    );
}

pub fn line_length(pts: &[Cp]) -> f64 {
    pts.windows(2).map(|w| w[0].dist(&w[1])).sum()
}

pub fn point_along_line(pts: &[Cp], dist: f64) -> Option<(Cp, f64)> {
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

pub fn offset_polyline(pts: &[Cp], offset: f64) -> Vec<Cp> {
    let mut result = Vec::with_capacity(pts.len());
    for i in 0..pts.len() {
        let angle = if i + 1 < pts.len() {
            pts[i].angle_to(&pts[i + 1])
        } else if i > 0 {
            pts[i - 1].angle_to(&pts[i])
        } else {
            0.0
        };
        result.push(pts[i].offset(angle + std::f64::consts::FRAC_PI_2, offset));
    }
    result
}

pub fn polyline(pts: &[Cp], opts: &MilGraphicOptions, out: &mut String, bbox: &mut BBox) {
    if pts.len() < 2 {
        return;
    }
    emit_path_stroked(out, &polyline_d(pts), opts);
    bbox.expand_pts(pts);
}

pub fn polygon(pts: &[Cp], opts: &MilGraphicOptions, out: &mut String, bbox: &mut BBox) {
    if pts.len() < 3 {
        return;
    }
    emit_path(out, &polygon_d(pts), opts);
    bbox.expand_pts(pts);
}

pub fn arrow_line(pts: &[Cp], opts: &MilGraphicOptions, out: &mut String, bbox: &mut BBox) {
    if pts.len() < 2 {
        return;
    }
    emit_path_stroked(out, &polyline_d(pts), opts);
    let n = pts.len();
    arrow_filled(out, pts[n - 2], pts[n - 1], opts);
    bbox.expand_pts(pts);
}

pub fn double_arrow_line(pts: &[Cp], opts: &MilGraphicOptions, out: &mut String, bbox: &mut BBox) {
    if pts.len() < 2 {
        return;
    }
    emit_path_stroked(out, &polyline_d(pts), opts);
    let n = pts.len();
    arrow_filled(out, pts[1], pts[0], opts);
    arrow_filled(out, pts[n - 2], pts[n - 1], opts);
    bbox.expand_pts(pts);
}
