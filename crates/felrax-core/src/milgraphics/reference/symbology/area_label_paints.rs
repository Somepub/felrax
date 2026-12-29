use crate::milgraphics::reference::name::Name;
use crate::milgraphics::reference::symbology::boundary_break_paints::{
    ring_center, ring_crossing_point,
};
use crate::milgraphics::reference::symbology::decorations::upright_rotation;
use crate::milgraphics::reference::symbology::label_fit::{
    cap_label_to_graphic_share, fit_label_scale, label_gap_px,
};
use crate::milgraphics::reference::symbology::paint_functions::{
    centered_label, full_label, label_text, legible_designation, scale_of,
};
use crate::milgraphics::reference::symbology::style::{
    BASE_FONT_SIZE_PX, CONFIGURED_LABEL_SCALE, ENEMY, FONT, MIN_LEGIBLE_TEXT_PX,
};
use crate::milgraphics::reference::types::{Align, Baseline, Context, Feature, P, Paint, Text};
use std::f64::consts::{FRAC_PI_2, PI};

const CENTRED_LABEL_SHARE: f64 = 0.4;
const BELOW_SHAPE_GAP_PX: f64 = 10.0;

struct Block<'a> {
    at: P,
    lines: Vec<&'a str>,
    designation: &'a str,
    prefix: &'a str,
}

impl Block<'_> {
    fn paint_with_flanks(self, feature: &Feature, context: &Context) -> Vec<Paint> {
        let at = self.at;
        let lines: Vec<_> = self
            .lines
            .iter()
            .copied()
            .filter(|line| !line.is_empty())
            .collect();
        let mut paints = self.paint(feature, context);
        if feature.props.hostile {
            let desired = centred_scale(feature, context);
            let fitted = if lines.is_empty() {
                desired
            } else {
                fit_label_scale(feature, context, at, &lines, FONT, desired, 0.0)
            };
            let flanks = hostile_flanks(feature, context, name_scale(&paints).unwrap_or(fitted));
            paints.extend(flanks);
        }
        paints
    }

    fn paint(mut self, feature: &Feature, context: &Context) -> Vec<Paint> {
        self.lines.retain(|line| !line.is_empty());
        if self.lines.is_empty() {
            return Vec::new();
        }
        let desired = centred_scale(feature, context);
        let fitted = fit_label_scale(feature, context, self.at, &self.lines, FONT, desired, 0.0);
        let shrinks = !self.prefix.trim().is_empty()
            && !self.designation.is_empty()
            && BASE_FONT_SIZE_PX * fitted < MIN_LEGIBLE_TEXT_PX;
        if !shrinks {
            return vec![stack(self.at, &self.lines, fitted, 0.0)];
        }
        let (text, scale) = legible_designation(
            self.designation.to_owned(),
            self.prefix,
            fitted,
            FONT,
            shorter_side_px(feature, context),
        );
        if text.is_empty() {
            Vec::new()
        } else {
            vec![stack(self.at, &[&text], scale, 0.0)]
        }
    }
}

fn name_scale(paints: &[Paint]) -> Option<f64> {
    paints
        .iter()
        .find_map(|paint| paint.text.as_ref())
        .and_then(|text| text.scale)
}

fn hostile_flanks(feature: &Feature, context: &Context, name_scale: f64) -> Vec<Paint> {
    let Some(ring) = feature.ring.as_ref().filter(|ring| ring.len() >= 4) else {
        return Vec::new();
    };
    let center = ring_center(ring);
    let scale = centred_scale(feature, context).min(
        scale_of(feature, context)
            .min(name_scale)
            .max(MIN_LEGIBLE_TEXT_PX / BASE_FONT_SIZE_PX),
    );
    [0.0, PI]
        .into_iter()
        .filter_map(|angle| ring_crossing_point(ring, center, angle))
        .map(|at| centered_label(at, ENEMY, FONT, scale, None))
        .collect()
}

fn centred_scale(feature: &Feature, context: &Context) -> f64 {
    cap_label_to_graphic_share(
        CONFIGURED_LABEL_SCALE,
        feature,
        context,
        BASE_FONT_SIZE_PX,
        CENTRED_LABEL_SHARE,
    )
}

fn stack(at: P, lines: &[&str], scale: f64, rotation: f64) -> Paint {
    centered_label(at, lines.join("\n"), FONT, scale, Some(rotation))
}

fn fitted_stack(at: P, lines: &[&str], feature: &Feature, context: &Context) -> Vec<Paint> {
    let desired = centred_scale(feature, context);
    let scale = fit_label_scale(feature, context, at, lines, FONT, desired, 0.0);
    vec![stack(at, lines, scale, 0.0)]
}

pub fn shorter_side_px(feature: &Feature, context: &Context) -> f64 {
    feature.bounds.map_or(f64::INFINITY, |bounds| {
        bounds.width().min(bounds.height()) / context.resolution
    })
}

pub fn zone_label_paint(
    name: Name,
    _irregular: bool,
    feature: &Feature,
    context: &Context,
) -> Vec<Paint> {
    let Some(at) = feature.geometry.as_point() else {
        return Vec::new();
    };
    let prefix = name.label();
    Block {
        at,
        lines: vec![prefix, feature.designation().trim()],
        designation: prefix,
        prefix,
    }
    .paint(feature, context)
}

fn stacked_literals(name: Name) -> Option<(&'static [&'static str], bool)> {
    Some(match name {
        Name::FreeFireAreaCircular
        | Name::FreeFireAreaIrregular
        | Name::FreeFireAreaRectangular => (&["FFA"], true),
        Name::NoFireAreaCircular | Name::NoFireAreaIrregular | Name::NoFireAreaRectangular => {
            (&["NFA"], true)
        }
        Name::RestrictiveFireAreaCircular
        | Name::RestrictiveFireAreaIrregular
        | Name::RestrictiveFireAreaRectangular => (&["RFA"], true),
        Name::KillZone => (&["KILL ZONE"], true),
        Name::ForwardArmingAndRefuelingPoint => (&["FARP"], true),
        Name::DetaineeHoldingArea => (&["DHA"], true),
        Name::RefugeeHoldingArea => (&["REFUGEE", "HOLDING AREA"], true),
        Name::RegimentalSupportArea => (&["RSA"], false),
        Name::BombArea => (&["BOMB"], false),
        Name::TerminallyGuidedMunitionFootprint => (&["TGMF"], false),
        Name::Encirclement | Name::UnexplodedExplosiveOrdnanceArea => (&[], false),
        _ => return None,
    })
}

pub fn area_label_stack_paint(
    name: Name,
    before: &[&'static str],
    literal_lines: Option<&[&'static str]>,
    with_designation: bool,
    feature: &Feature,
    context: &Context,
) -> Vec<Paint> {
    let Some(at) = feature.geometry.as_point() else {
        return Vec::new();
    };
    let (literals, with_designation) = match (literal_lines, stacked_literals(name)) {
        (None, Some((lines, named))) => (Some(lines), with_designation && named),
        _ => (literal_lines, with_designation),
    };
    let named = feature.designation().trim();
    let titled = match literals {
        Some(_) => named.to_owned(),
        None => full_label(name, named).trim().to_owned(),
    };
    let designation = if with_designation { &titled } else { "" };
    let mut lines = before.to_vec();
    lines.extend(literals.unwrap_or_default());
    lines.push(designation);
    Block {
        at,
        lines,
        designation,
        prefix: literals.map_or(name.label(), |_| ""),
    }
    .paint(feature, context)
}

pub fn base_label_paint(name: Name, feature: &Feature, context: &Context) -> Vec<Paint> {
    let mut paints = area_label_stack_paint(name, &[], None, true, feature, context);
    if feature.props.hostile {
        let scale = name_scale(&paints).unwrap_or_else(|| centred_scale(feature, context));
        paints.extend(hostile_flanks(feature, context, scale));
    }
    paints
}

pub fn below_shape_literal_paint(
    literal: &'static str,
    feature: &Feature,
    context: &Context,
) -> Vec<Paint> {
    let Some(bounds) = feature.bounds else {
        return Vec::new();
    };
    let scale = scale_of(feature, context);
    let gap = label_gap_px(BELOW_SHAPE_GAP_PX, scale) * context.resolution;
    vec![Paint::text(
        [(bounds.min_x + bounds.max_x) / 2.0, bounds.min_y - gap],
        Text {
            align: Some(Align::Center),
            baseline: Some(Baseline::Top),
            scale: Some(scale),
            ..label_text(literal, FONT)
        },
    )]
}

pub fn area_default_label_paint(
    name: Name,
    with_prefix: bool,
    corps: bool,
    feature: &Feature,
    context: &Context,
) -> Vec<Paint> {
    if with_prefix && !corps && stacked_literals(name).is_some() {
        return area_label_stack_paint(name, &[], None, true, feature, context);
    }
    let Some(at) = feature.geometry.as_point() else {
        return Vec::new();
    };
    let (text, prefix) = if with_prefix {
        (full_label(name, feature.designation()), name.label())
    } else {
        (feature.designation().trim().to_owned(), "")
    };
    let block = Block {
        at,
        lines: vec![&text],
        designation: &text,
        prefix,
    };
    if corps {
        block.paint_with_flanks(feature, context)
    } else {
        block.paint(feature, context)
    }
}

pub fn human_terrain_label_paint(feature: &Feature, context: &Context) -> Vec<Paint> {
    feature.geometry.as_point().map_or_else(Vec::new, |at| {
        fitted_stack(at, &[Name::HumanTerrain.label()], feature, context)
    })
}

pub fn action_area_label_paint(name: Name, feature: &Feature, context: &Context) -> Vec<Paint> {
    let Some(at) = feature.geometry.as_point() else {
        return Vec::new();
    };
    let literal = match name {
        Name::SubmarineGeneratedActionArea => "SGSA",
        _ => name.label(),
    };
    let designation = feature.designation().trim();
    let titled = if literal.is_empty() || designation.is_empty() {
        format!("{literal}{designation}")
    } else {
        format!("{literal} - {designation}")
    };
    Block {
        at,
        lines: vec![&titled],
        designation: &titled,
        prefix: literal,
    }
    .paint_with_flanks(feature, context)
}

pub fn group_or_series_of_targets_label_paint(
    name: Name,
    feature: &Feature,
    context: &Context,
) -> Vec<Paint> {
    let text = full_label(name, feature.designation());
    let text = text.trim();
    let (Some(at), Some([from, to]), false) = (
        feature.geometry.as_point(),
        feature.label_segment,
        text.is_empty(),
    ) else {
        return Vec::new();
    };
    vec![stack(
        at,
        &[text],
        scale_of(feature, context),
        upright_rotation(from, to),
    )]
}

pub fn smoke_obscurant_label_paint(feature: &Feature, context: &Context) -> Vec<Paint> {
    let Some(at) = feature.geometry.as_point() else {
        return Vec::new();
    };
    let mut lines = vec![feature.designation().trim(), "SMOKE"];
    lines.retain(|line| !line.is_empty());
    fitted_stack(at, &lines, feature, context)
}

fn artillery_marker_spots(ring: Option<&Vec<P>>) -> Option<Vec<P>> {
    let ring = ring.filter(|ring| ring.len() >= 4)?;
    let open = if ring.first() == ring.last() {
        &ring[..ring.len() - 1]
    } else {
        ring
    };
    if let &[a, b, c, d] = open {
        let middle = |p: P, q: P| [(p[0] + q[0]) / 2.0, (p[1] + q[1]) / 2.0];
        return Some(vec![middle(a, b), middle(b, c), middle(c, d), middle(d, a)]);
    }
    let center = ring_center(ring);
    [FRAC_PI_2, -FRAC_PI_2, PI, 0.0]
        .into_iter()
        .map(|angle| ring_crossing_point(ring, center, angle))
        .collect()
}

pub fn position_area_artillery_label_paint(
    name: Name,
    feature: &Feature,
    context: &Context,
) -> Vec<Paint> {
    let Some(bounds) = feature.bounds else {
        return Vec::new();
    };
    let cx = (bounds.min_x + bounds.max_x) / 2.0;
    let cy = (bounds.min_y + bounds.max_y) / 2.0;
    let spots = artillery_marker_spots(feature.ring.as_ref()).unwrap_or_else(|| {
        vec![
            [cx, bounds.max_y],
            [cx, bounds.min_y],
            [bounds.min_x, cy],
            [bounds.max_x, cy],
        ]
    });
    let marker_scale = scale_of(feature, context);
    let mut paints: Vec<Paint> = spots
        .into_iter()
        .map(|at| stack(at, &["PAA"], marker_scale, 0.0))
        .collect();
    if let Some(at) = feature.geometry.as_point() {
        let text = full_label(name, feature.designation());
        let designation = text.trim();
        paints.extend(
            Block {
                at,
                lines: vec![designation],
                designation,
                prefix: name.label(),
            }
            .paint(feature, context),
        );
    }
    paints
}
