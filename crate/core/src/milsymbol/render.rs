use std::fmt::Write as _;

use super::MilSymbolOptions;
use super::bbox::BBox;
use super::geo::{BaseGeom, Shape};
use super::meta::SymbolMetadata;
use super::types::{Affiliation, Context, Dimension};

pub struct Elem {
    pub tag: Tag,
    pub fill: Option<&'static str>,
    pub fill_dyn: Option<String>,
    pub fill_opacity: Option<f64>,
    pub stroke: Option<String>,
    pub stroke_width: Option<f64>,
    pub dasharray: Option<&'static str>,
    pub linecap: Option<&'static str>,
}

pub enum Tag {
    Path(&'static str),
    PathDyn(String),
    Circle(f64, f64, f64),
    Text {
        x: f64,
        y: f64,
        body: String,
        font_size: f64,
        font_weight: &'static str,
        anchor: &'static str,
    },
}

impl Elem {
    pub fn path(d: &'static str) -> Self {
        Self {
            tag: Tag::Path(d),
            fill: None,
            fill_dyn: None,
            fill_opacity: None,
            stroke: None,
            stroke_width: None,
            dasharray: None,
            linecap: None,
        }
    }
    pub fn path_dyn(d: String) -> Self {
        Self {
            tag: Tag::PathDyn(d),
            fill: None,
            fill_dyn: None,
            fill_opacity: None,
            stroke: None,
            stroke_width: None,
            dasharray: None,
            linecap: None,
        }
    }
    pub fn circle(cx: f64, cy: f64, r: f64) -> Self {
        Self {
            tag: Tag::Circle(cx, cy, r),
            fill: None,
            fill_dyn: None,
            fill_opacity: None,
            stroke: None,
            stroke_width: None,
            dasharray: None,
            linecap: None,
        }
    }
    pub fn text(x: f64, y: f64, body: &str, font_size: f64) -> Self {
        Self {
            tag: Tag::Text {
                x,
                y,
                body: body.into(),
                font_size,
                font_weight: "bold",
                anchor: "middle",
            },
            fill: None,
            fill_dyn: None,
            fill_opacity: None,
            stroke: None,
            stroke_width: None,
            dasharray: None,
            linecap: None,
        }
    }
}

pub fn shape_to_elem(s: &Shape) -> Elem {
    match s {
        Shape::Path(d) => Elem::path(d),
        Shape::Circle(cx, cy, r) => Elem::circle(*cx, *cy, *r),
    }
}

pub fn emit_elem(svg: &mut String, e: &Elem, default_sw: f64) {
    match &e.tag {
        Tag::Path(d) => {
            let _ = write!(svg, "<path d=\"{d}\"");
            emit_attrs(svg, e, default_sw);
            svg.push_str("/>");
        }
        Tag::PathDyn(d) => {
            let _ = write!(svg, "<path d=\"{}\"", esc(d));
            emit_attrs(svg, e, default_sw);
            svg.push_str("/>");
        }
        Tag::Circle(cx, cy, r) => {
            let _ = write!(svg, "<circle cx=\"{cx}\" cy=\"{cy}\" r=\"{r}\"");
            emit_attrs(svg, e, default_sw);
            svg.push_str("/>");
        }
        Tag::Text {
            x,
            y,
            body,
            font_size,
            font_weight,
            anchor,
        } => {
            let _ = write!(
                svg,
                "<text x=\"{x}\" y=\"{y}\" text-anchor=\"{anchor}\" \
                font-size=\"{font_size}\" font-family=\"Noto Sans\" \
                font-weight=\"{font_weight}\" paint-order=\"stroke fill\""
            );
            emit_attrs(svg, e, default_sw);
            let _ = write!(svg, ">{}</text>", esc(body));
        }
    }
}

fn emit_attrs(svg: &mut String, e: &Elem, dsw: f64) {
    if let Some(ref dyn_fill) = e.fill_dyn {
        if dyn_fill.is_empty() {
            svg.push_str(" fill=\"none\"");
        } else {
            let _ = write!(svg, " fill=\"{}\"", esc(dyn_fill));
        }
    } else {
        match e.fill {
            Some("") | None => svg.push_str(" fill=\"none\""),
            Some(c) => {
                let _ = write!(svg, " fill=\"{c}\"");
            }
        }
    }
    if let Some(o) = e.fill_opacity {
        let _ = write!(svg, " fill-opacity=\"{o}\"");
    }
    if let Some(ref s) = e.stroke {
        if s == "none" || s.is_empty() {
            svg.push_str(" stroke=\"none\"");
        } else {
            let _ = write!(svg, " stroke=\"{}\"", esc(s));
            let sw = e.stroke_width.unwrap_or(dsw);
            let _ = write!(svg, " stroke-width=\"{sw}\"");
        }
    }
    if let Some(da) = e.dasharray {
        let _ = write!(svg, " stroke-dasharray=\"{da}\"");
    }
    if let Some(lc) = e.linecap {
        let _ = write!(svg, " stroke-linecap=\"{lc}\" stroke-linejoin=\"{lc}\"");
    }
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

pub fn build_outline(
    opts: &MilSymbolOptions,
    geom: &BaseGeom,
    frame_col: &str,
    sw: f64,
    elems: &mut Vec<Elem>,
) {
    if opts.frame && opts.outline_width > 0.0 && !frame_col.is_empty() {
        let mut ol = shape_to_elem(&geom.shape);
        ol.fill = Some("");
        ol.stroke = Some(opts.outline_color.into());
        ol.stroke_width = Some(sw + 2.0 * opts.outline_width);
        ol.linecap = Some("round");
        elems.push(ol);
    }
}

pub fn build_frame(
    meta: &SymbolMetadata,
    opts: &MilSymbolOptions,
    geom: &BaseGeom,
    fill_col: &str,
    frame_col: &str,
    sw: f64,
    elems: &mut Vec<Elem>,
) {
    if !meta.frame && opts.icon {
        return;
    }
    let mut fr = shape_to_elem(&geom.shape);
    if !fill_col.is_empty() {
        fr.fill_dyn = Some(fill_col.into());
        fr.fill_opacity = Some(opts.fill_opacity);
    } else {
        fr.fill = Some("");
    }
    fr.stroke = Some(if frame_col.is_empty() {
        "none".into()
    } else {
        frame_col.into()
    });
    fr.stroke_width = Some(sw);
    if let Some(da) = meta.not_present {
        if opts.mono_color || !opts.fill {
            fr.dasharray = Some(da);
        }
    }
    elems.push(fr);
}

pub fn build_not_present_overlay(
    meta: &SymbolMetadata,
    opts: &MilSymbolOptions,
    geom: &BaseGeom,
    elems: &mut Vec<Elem>,
) {
    if meta.fill && meta.frame {
        if let Some(da) = meta.not_present {
            let mut ov = shape_to_elem(&geom.shape);
            ov.fill = Some("");
            ov.stroke = Some("rgb(239,239,239)".into());
            ov.stroke_width = Some(opts.stroke_width + 1.0);
            ov.dasharray = Some(da);
            elems.push(ov);
        }
    }
}

pub fn build_dimension_unknown(meta: &SymbolMetadata, frame_col: &str, elems: &mut Vec<Elem>) {
    if meta.dimension_unknown && !frame_col.is_empty() {
        let mut q = Elem::text(100.0, 127.0, "?", 80.0);
        q.fill_dyn = Some(frame_col.into());
        elems.push(q);
    }
}

pub fn build_context_letter(
    meta: &SymbolMetadata,
    geom: &BaseGeom,
    frame_col: &str,
    elems: &mut Vec<Elem>,
    bbox: &mut BBox,
) {
    if meta.context == Context::Reality || frame_col.is_empty() {
        return;
    }
    let spacing: f64 = if meta.affiliation == Affiliation::Unknown
        || (meta.affiliation == Affiliation::Hostile && meta.dimension != Dimension::Subsurface)
    {
        -10.0
    } else {
        10.0
    };
    let (letter, y) = match meta.context {
        Context::Exercise if meta.joker => ("J", 40.0),
        Context::Exercise if meta.faker => ("K", 40.0),
        Context::Exercise => ("X", 50.0),
        Context::Simulation => ("S", 40.0),
        _ => unreachable!(),
    };
    let x = geom.bbox.x2 + spacing;
    let mut t = Elem::text(x, y, letter, 35.0);
    t.fill_dyn = Some(frame_col.into());
    elems.push(t);
    bbox.merge_opt(None, Some(y - 25.0), Some(x + 22.0), None);
}

pub fn build_dimension_decorators(meta: &SymbolMetadata, frame_col: &str, elems: &mut Vec<Elem>) {
    if frame_col.is_empty() {
        return;
    }
    if meta.space {
        if let Some(d) = space_path(meta.affiliation) {
            let mut e = Elem::path(d);
            e.fill_dyn = Some(frame_col.into());
            e.stroke = Some("none".into());
            elems.push(e);
        }
    }
    if meta.activity {
        if let Some(d) = activity_path(meta.affiliation) {
            let mut e = Elem::path(d);
            e.fill_dyn = Some(frame_col.into());
            e.stroke = Some("none".into());
            elems.push(e);
        }
    }
    if meta.cyberspace {
        if let Some(d) = cyberspace_path(meta.affiliation) {
            let mut e = Elem::path(d);
            e.fill_dyn = Some(frame_col.into());
            e.stroke = Some("none".into());
            elems.push(e);
        }
    }
}

pub fn build_hq_staff(
    meta: &SymbolMetadata,
    opts: &MilSymbolOptions,
    geom: &BaseGeom,
    frame_col: &str,
    elems: &mut Vec<Elem>,
    bbox: &mut BBox,
) {
    if !meta.headquarters || frame_col.is_empty() {
        return;
    }
    let y2 = geom.bbox.y2 + opts.hq_staff_length;
    let mut e = Elem::path_dyn(format!(
        "M{},{} L{},{}",
        geom.bbox.x1, geom.bbox.y2, geom.bbox.x1, y2
    ));
    e.fill = Some("");
    e.stroke = Some(frame_col.into());
    e.stroke_width = Some(opts.stroke_width);
    elems.push(e);
    bbox.merge_opt(None, None, None, Some(y2));
}

pub fn build_task_force(
    meta: &SymbolMetadata,
    geom: &BaseGeom,
    frame_col: &str,
    opts: &MilSymbolOptions,
    elems: &mut Vec<Elem>,
    bbox: &mut BBox,
) {
    if !meta.task_force || frame_col.is_empty() {
        return;
    }
    let w = match meta.echelon {
        Some(super::types::Echelon::CorpsMef) => 110.0,
        Some(super::types::Echelon::Army) => 145.0,
        Some(super::types::Echelon::ArmyGroupFront) => 180.0,
        Some(super::types::Echelon::RegionTheater) => 215.0,
        _ => 90.0,
    };
    let h = w / 2.0;
    let mut e = Elem::path_dyn(format!(
        "M{},{} L{},{} {},{} {},{}",
        100.0 - h,
        geom.bbox.y1,
        100.0 - h,
        geom.bbox.y1 - 40.0,
        100.0 + h,
        geom.bbox.y1 - 40.0,
        100.0 + h,
        geom.bbox.y1,
    ));
    e.fill = Some("");
    e.stroke = Some(frame_col.into());
    e.stroke_width = Some(opts.stroke_width);
    elems.push(e);
    bbox.merge_opt(
        Some(100.0 - h),
        Some(geom.bbox.y1 - 40.0),
        Some(100.0 + h),
        None,
    );
}

pub fn build_installation(
    meta: &SymbolMetadata,
    opts: &MilSymbolOptions,
    geom: &BaseGeom,
    frame_col: &str,
    aff: Affiliation,
    elems: &mut Vec<Elem>,
    bbox: &mut BBox,
) {
    if !meta.installation || frame_col.is_empty() {
        return;
    }
    let gap = match (meta.dimension, aff) {
        (Dimension::Air | Dimension::Sea, Affiliation::Hostile)
        | (Dimension::Ground, Affiliation::Hostile) => 14.0,
        (Dimension::Air | Dimension::Sea, Affiliation::Unknown | Affiliation::Friend) => 2.0,
        (Dimension::Ground, Affiliation::Unknown) => 2.0,
        _ => 0.0,
    };
    let by1 = geom.bbox.y1;
    let sw2 = opts.stroke_width / 2.0;
    let mut e = Elem::path_dyn(format!(
        "M85,{} 85,{} 115,{} 115,{} 100,{} Z",
        by1 + gap - sw2,
        by1 - 10.0,
        by1 - 10.0,
        by1 + gap - sw2,
        by1 - opts.stroke_width,
    ));
    e.fill_dyn = Some(frame_col.into());
    e.stroke = Some(frame_col.into());
    e.stroke_width = Some(opts.stroke_width);
    elems.push(e);
    bbox.merge_opt(None, Some(by1 - 10.0), None, None);
}

pub fn build_feint_dummy(
    meta: &SymbolMetadata,
    opts: &MilSymbolOptions,
    geom: &BaseGeom,
    frame_col: &str,
    elems: &mut Vec<Elem>,
    bbox: &mut BBox,
) {
    if !meta.feint_dummy || frame_col.is_empty() {
        return;
    }
    let top = geom.bbox.y1 - geom.bbox.width() / 2.0;
    let mut e = Elem::path_dyn(format!(
        "M100,{} L{},{} M100,{} L{},{}",
        top, geom.bbox.x1, geom.bbox.y1, top, geom.bbox.x2, geom.bbox.y1,
    ));
    e.fill = Some("");
    e.stroke = Some(frame_col.into());
    e.stroke_width = Some(opts.stroke_width);
    e.dasharray = Some("8,8");
    elems.push(e);
    bbox.merge_opt(None, Some(top), None, None);
}

fn space_path(a: Affiliation) -> Option<&'static str> {
    Some(match a {
        Affiliation::Friend => {
            "M 100,30 C 90,30 80,35 68.65625,50 l 62.6875,0 C 120,35 110,30 100,30"
        }
        Affiliation::Hostile => "M67,50 L100,20 133,50 z",
        Affiliation::Neutral => "M45,50 l0,-20 110,0 0,20 z",
        Affiliation::Unknown => {
            "M 100 22.5 C 85 22.5 70 31.669211 66 50 L 134 50 C 130 31.669204 115 22.5 100 22.5 z"
        }
    })
}

fn activity_path(a: Affiliation) -> Option<&'static str> {
    Some(match a {
        Affiliation::Friend => {
            "m 160,135 0,15 15,0 0,-15 z m -135,0 15,0 0,15 -15,0 z m 135,-85 0,15 15,0 0,-15 z m -135,0 15,0 0,15 -15,0 z"
        }
        Affiliation::Hostile => {
            "M 100 28 L 89.40625 38.59375 L 100 49.21875 L 110.59375 38.59375 L 100 28 z M 38.6875 89.3125 L 28.0625 99.9375 L 38.6875 110.53125 L 49.28125 99.9375 L 38.6875 89.3125 z M 161.40625 89.40625 L 150.78125 100 L 161.40625 110.59375 L 172 100 L 161.40625 89.40625 z M 99.9375 150.71875 L 89.3125 161.3125 L 99.9375 171.9375 L 110.53125 161.3125 L 99.9375 150.71875"
        }
        Affiliation::Neutral => {
            "m 140,140 15,0 0,15 -15,0 z m -80,0 0,15 -15,0 0,-15 z m 80,-80 0,-15 15,0 0,15 z m -80,0 -15,0 0,-15 15,0 z"
        }
        Affiliation::Unknown => {
            "M 107.96875 31.46875 L 92.03125 31.71875 L 92.03125 46.4375 L 107.71875 46.4375 L 107.96875 31.46875 z M 47.03125 92.5 L 31.09375 92.75 L 31.09375 107.5 L 46.78125 107.5 L 47.03125 92.5 z M 168.4375 92.5 L 152.5 92.75 L 152.5 107.5 L 168.1875 107.5 L 168.4375 92.5 z M 107.96875 153.5625 L 92.03125 153.8125 L 92.03125 168.53125 L 107.71875 168.53125 L 107.96875 153.5625 z"
        }
    })
}

fn cyberspace_path(a: Affiliation) -> Option<&'static str> {
    Some(match a {
        Affiliation::Friend => "m 135,150 40,-40 0,40 z",
        Affiliation::Hostile => "m 150,78 0,44 22,-22 z",
        Affiliation::Neutral => "m 115,155 40,-40 0,40 z",
        Affiliation::Unknown => "M 150 65.7 L 150 134 C 176 123 176 77.2 150 65.7 z",
    })
}
