//! Render handling for the military symbol renderer.

use super::MilSymbolOptions;
use super::geo::{BaseGeom, Shape};
use super::meta::SymbolMetadata;
use super::modifiers::ModifierCtx;
use super::{Affiliation, Context, Dimension, Echelon};
use crate::bbox::BBox;
use std::fmt::Write as _;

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
    RawSvg(String),
}

impl Elem {
    fn base() -> Self {
        Self {
            tag: Tag::Path(""),
            fill: None,
            fill_dyn: None,
            fill_opacity: None,
            stroke: None,
            stroke_width: None,
            dasharray: None,
            linecap: None,
        }
    }

    pub fn path(d: &'static str) -> Self {
        Self {
            tag: Tag::Path(d),
            ..Self::base()
        }
    }

    pub fn path_dyn(d: String) -> Self {
        Self {
            tag: Tag::PathDyn(d),
            ..Self::base()
        }
    }

    pub fn circle(cx: f64, cy: f64, r: f64) -> Self {
        Self {
            tag: Tag::Circle(cx, cy, r),
            ..Self::base()
        }
    }

    pub fn text(x: f64, y: f64, body: &str, font_size: f64) -> Self {
        Self {
            tag: Tag::Text {
                x,
                y,
                body: body.into(),
                font_size,
                font_weight: "700",
                anchor: "middle",
            },
            ..Self::base()
        }
    }

    pub fn raw_svg(content: String) -> Self {
        Self {
            tag: Tag::RawSvg(content),
            ..Self::base()
        }
    }

    pub fn with_fill(mut self, fill: &'static str) -> Self {
        self.fill = Some(fill);
        self
    }

    pub fn with_fill_dyn(mut self, fill: impl Into<String>) -> Self {
        self.fill_dyn = Some(fill.into());
        self
    }

    pub fn with_stroke(mut self, s: impl Into<String>) -> Self {
        self.stroke = Some(s.into());
        self
    }

    pub fn with_stroke_width(mut self, w: f64) -> Self {
        self.stroke_width = Some(w);
        self
    }

    pub fn with_dasharray(mut self, da: &'static str) -> Self {
        self.dasharray = Some(da);
        self
    }

    pub fn with_linecap(mut self, lc: &'static str) -> Self {
        self.linecap = Some(lc);
        self
    }

    pub fn set_anchor(&mut self, anchor: &'static str) {
        if let Tag::Text { anchor: a, .. } = &mut self.tag {
            *a = anchor;
        }
    }
}

fn shape_to_elem(s: &Shape) -> Elem {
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
        Tag::RawSvg(content) => {
            svg.push_str(content);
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

pub struct SymbolBuilder<'a> {
    meta: &'a SymbolMetadata,
    opts: &'a MilSymbolOptions,
    geom: &'a BaseGeom,
    fill_col: &'a str,
    frame_col: &'a str,
    stroke_width: f64,
    pub elems: Vec<Elem>,
    pub bbox: BBox,
}

impl<'a> SymbolBuilder<'a> {
    pub fn new(
        meta: &'a SymbolMetadata,
        opts: &'a MilSymbolOptions,
        geom: &'a BaseGeom,
        fill_col: &'a str,
        frame_col: &'a str,
        sw: f64,
    ) -> Self {
        Self {
            meta,
            opts,
            geom,
            fill_col,
            frame_col,
            stroke_width: sw,
            elems: Vec::with_capacity(16),
            bbox: geom.bbox,
        }
    }

    fn push(&mut self, e: Elem) {
        self.elems.push(e);
    }

    fn outside_frame_color(&self) -> &str {
        self.opts.outside_frame_color.unwrap_or(self.frame_col)
    }

    pub fn outline(&mut self) -> &mut Self {
        if self.opts.frame && self.opts.outline_width > 0.0 && !self.frame_col.is_empty() {
            self.push(
                shape_to_elem(&self.geom.shape)
                    .with_fill("")
                    .with_stroke(self.opts.outline_color)
                    .with_stroke_width(self.stroke_width + 2.0 * self.opts.outline_width)
                    .with_linecap("round"),
            );
        }
        self
    }

    pub fn frame(&mut self) -> &mut Self {
        if !self.meta.frame && self.opts.icon {
            return self;
        }
        let mut fr = shape_to_elem(&self.geom.shape);
        if !self.fill_col.is_empty() {
            fr.fill_dyn = Some(self.fill_col.into());
            fr.fill_opacity = Some(self.opts.fill_opacity);
        } else {
            fr.fill = Some("");
        }
        fr.stroke = Some(if self.frame_col.is_empty() {
            "none".into()
        } else {
            self.frame_col.into()
        });
        fr.stroke_width = Some(self.stroke_width);
        if let Some(da) = self.meta.not_present
            && (self.opts.mono_color || !self.opts.fill)
        {
            fr.dasharray = Some(da);
        }
        self.push(fr);
        self
    }

    pub fn dimension_decorators(&mut self) -> &mut Self {
        if self.frame_col.is_empty() {
            return self;
        }
        let fc = self.frame_col;
        let mut decorator = |path: Option<&'static str>| {
            if let Some(d) = path {
                self.elems
                    .push(Elem::path(d).with_fill_dyn(fc).with_stroke("none"));
            }
        };
        if self.meta.space {
            decorator(space_path(self.meta.affiliation));
        }
        if self.meta.activity {
            decorator(activity_path(self.meta.affiliation));
        }
        self
    }

    pub fn not_present_overlay(&mut self) -> &mut Self {
        if self.meta.fill
            && self.meta.frame
            && let Some(da) = self.meta.not_present
        {
            self.push(
                shape_to_elem(&self.geom.shape)
                    .with_fill("")
                    .with_stroke("rgb(239,239,239)")
                    .with_stroke_width(self.opts.stroke_width + 1.0)
                    .with_dasharray(da),
            );
        }
        self
    }

    pub fn dimension_unknown(&mut self) -> &mut Self {
        if self.meta.dimension_unknown && !self.frame_col.is_empty() {
            self.push(Elem::text(100.0, 127.0, "?", 80.0).with_fill_dyn(self.frame_col));
        }
        self
    }

    pub fn context_letter(&mut self) -> &mut Self {
        if self.meta.context == Context::Reality
            || self.frame_col.is_empty()
            || self.meta.symbol_set == "25"
        {
            return self;
        }
        let spacing: f64 = if self.meta.affiliation == Affiliation::Unknown
            || (self.meta.affiliation == Affiliation::Hostile
                && self.meta.dimension != Dimension::Subsurface)
        {
            -10.0
        } else {
            10.0
        };
        let (letter, y) = match self.meta.context {
            Context::Exercise if self.meta.joker => ("J", 40.0),
            Context::Exercise if self.meta.faker => ("K", 40.0),
            Context::Exercise => ("X", 50.0),
            Context::Simulation => ("S", 40.0),
            _ => return self,
        };
        let x = self.geom.bbox.x2() + spacing;
        self.push(Elem::text(x, y, letter, 35.0).with_fill_dyn(self.outside_frame_color()));
        self.bbox.extend(None, Some(y - 25.0), Some(x + 22.0), None);
        self
    }

    pub fn hq_staff(&mut self) -> &mut Self {
        if !self.meta.headquarters || self.frame_col.is_empty() {
            return self;
        }
        let y2 = self.geom.bbox.y2() + self.opts.hq_staff_length;
        self.push(
            Elem::path_dyn(format!(
                "M{},{} L{},{}",
                self.geom.bbox.x1(),
                self.geom.bbox.y2(),
                self.geom.bbox.x1(),
                y2
            ))
            .with_fill("")
            .with_stroke(self.outside_frame_color())
            .with_stroke_width(self.opts.stroke_width),
        );
        self.bbox.extend(None, None, None, Some(y2));
        self
    }

    pub fn leadership(&mut self) -> &mut Self {
        if self.meta.leadership.is_none() || self.frame_col.is_empty() {
            return self;
        }
        self.push(
            Elem::path("M45,60 L100,35 155,60")
                .with_fill("")
                .with_stroke(self.outside_frame_color())
                .with_stroke_width(self.stroke_width),
        );
        self.bbox.extend(None, Some(25.0), None, None);
        self
    }

    pub fn task_force(&mut self) -> &mut Self {
        if !self.meta.task_force || self.frame_col.is_empty() {
            return self;
        }
        let w = match self.meta.echelon {
            Some(Echelon::CorpsMef) => 110.0,
            Some(Echelon::Army) => 145.0,
            Some(Echelon::ArmyGroupFront) => 180.0,
            Some(Echelon::RegionTheater) => 215.0,
            _ => 90.0,
        };
        let h = w / 2.0;
        self.push(
            Elem::path_dyn(format!(
                "M{},{} L{},{} {},{} {},{}",
                100.0 - h,
                self.geom.bbox.y1(),
                100.0 - h,
                self.geom.bbox.y1() - 40.0,
                100.0 + h,
                self.geom.bbox.y1() - 40.0,
                100.0 + h,
                self.geom.bbox.y1(),
            ))
            .with_fill("")
            .with_stroke(self.outside_frame_color())
            .with_stroke_width(self.opts.stroke_width),
        );
        self.bbox.extend(
            Some(100.0 - h),
            Some(self.geom.bbox.y1() - 40.0),
            Some(100.0 + h),
            None,
        );
        self
    }

    pub fn installation(&mut self) -> &mut Self {
        if !self.meta.installation || self.frame_col.is_empty() {
            return self;
        }
        let aff = self.meta.affiliation;
        let gap = match (self.meta.dimension, aff) {
            (Dimension::Air | Dimension::Sea, Affiliation::Hostile)
            | (Dimension::Ground, Affiliation::Hostile) => 14.0,
            (Dimension::Air | Dimension::Sea, Affiliation::Unknown | Affiliation::Friend) => 2.0,
            (Dimension::Ground, Affiliation::Unknown) => 2.0,
            _ => 0.0,
        };
        let by1 = self.geom.bbox.y1();
        let sw2 = self.opts.stroke_width / 2.0;
        self.push(
            Elem::path_dyn(format!(
                "M85,{} 85,{} 115,{} 115,{} 100,{} Z",
                by1 + gap - sw2,
                by1 - 10.0,
                by1 - 10.0,
                by1 + gap - sw2,
                by1 - self.opts.stroke_width,
            ))
            .with_fill_dyn(self.outside_frame_color())
            .with_stroke(self.outside_frame_color())
            .with_stroke_width(self.opts.stroke_width),
        );
        self.bbox.extend(None, Some(by1 - 10.0), None, None);
        self
    }

    pub fn feint_dummy(&mut self) -> &mut Self {
        if !self.meta.feint_dummy || self.frame_col.is_empty() {
            return self;
        }
        let top = self.geom.bbox.y1() - self.geom.bbox.width() / 2.0;
        self.push(
            Elem::path_dyn(format!(
                "M100,{} L{},{} M100,{} L{},{}",
                top,
                self.geom.bbox.x1(),
                self.geom.bbox.y1(),
                top,
                self.geom.bbox.x2(),
                self.geom.bbox.y1(),
            ))
            .with_fill("")
            .with_stroke(self.outside_frame_color())
            .with_stroke_width(self.opts.stroke_width)
            .with_dasharray("8,8"),
        );
        self.bbox.extend(None, Some(top), None, None);
        self
    }

    pub fn modifiers(&mut self) -> &mut Self {
        let geom_bbox = self.geom.bbox;
        let fc = self.frame_col.to_string();
        let sw = self.stroke_width;
        let meta_ech = self.meta.echelon;
        let meta_mob = self.meta.mobility;
        let meta_cond = self.meta.condition;
        let meta_inst = self.meta.installation;
        let meta_fill = self.meta.fill;
        let mono = self.opts.mono_color;
        let has_mob = meta_mob.is_some();

        let mut ctx = ModifierCtx::new(&mut self.elems, &mut self.bbox, &fc, sw);

        if let Some(ech) = meta_ech {
            let ip = if meta_inst { 15.0 } else { 0.0 };
            ctx.push_echelon(ech, &geom_bbox, ip);
        }
        if let Some(mob) = meta_mob {
            ctx.push_mobility(mob, &geom_bbox);
        }
        if let Some(cond) = meta_cond {
            ctx.push_condition(cond, &geom_bbox, meta_fill, !mono, has_mob);
        }

        self
    }

    pub fn icon(&mut self) -> &mut Self {
        if !self.opts.icon {
            return self;
        }
        if let Some(icon) = self.meta.main_icon() {
            let fc = self.frame_col;
            let affiliation = self.meta.affiliation;
            let identity = if affiliation == Affiliation::Hostile {
                fc
            } else {
                super::fill_palette(self.opts.color_mode).get_civilian(affiliation, false)
            };
            let colored = icon
                .svg
                .replace("\"identity\"", &format!("\"{identity}\""))
                .replace("stroke=\"black\"", &format!("stroke=\"{fc}\""))
                .replace("fill=\"black\"", &format!("fill=\"{fc}\""))
                .replace("font-family=\"Arial\"", "font-family=\"Noto Sans\"")
                .replace("font-weight=\"bold\"", "font-weight=\"700\"");
            // Control point paths carry an explicit catalog stroke, bypassing the frame style.
            let colored = if self.meta.symbol_set == "25" && self.opts.stroke_width > 4.0 {
                colored.replace(
                    r#"stroke-width="3""#,
                    &format!(r#"stroke-width="{}""#, self.opts.stroke_width),
                )
            } else {
                colored
            };
            self.push(Elem::raw_svg(colored));
        }
        self
    }

    pub fn text_fields(&mut self) -> &mut Self {
        let geom_bbox = self.geom.bbox;
        let fc = if self.opts.font_color.is_empty() {
            self.outside_frame_color().to_owned()
        } else {
            self.opts.font_color.clone()
        };
        let sw = self.stroke_width;

        let slots = self
            .meta
            .main_icon()
            .map(|icon| &icon.labels)
            .filter(|labels| !labels.is_empty());
        let mut ctx = ModifierCtx::new(&mut self.elems, &mut self.bbox, &fc, sw);
        match slots {
            Some(slots) => ctx.build_control_point_labels(self.opts, slots),
            None => ctx.build_text_fields(self.opts, &geom_bbox),
        }

        self
    }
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
