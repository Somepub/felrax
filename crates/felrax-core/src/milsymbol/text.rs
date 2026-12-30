//! Military symbol label layout and text rendering.

use super::modifiers::ModifierCtx;
use super::render::Elem;
use super::{MilSymbolOptions, TextFields};
use crate::bbox::BBox;
use crate::milsymbol::tables::LabelSlot;
use std::collections::BTreeMap;

fn approx_text_width(text: &str, font_size: f64) -> f64 {
    if text.is_empty() {
        0.0
    } else {
        (text.chars().count() as f64) * font_size * 0.62
    }
}

#[derive(Clone, Copy)]
struct TextOutline<'a> {
    color: &'a str,
    width: f64,
}

impl<'a> ModifierCtx<'a> {
    fn push_text(
        &mut self,
        position: (f64, f64),
        anchor: &'static str,
        font_size: f64,
        text: &str,
        outline: TextOutline<'_>,
    ) {
        if text.is_empty() || self.color.is_empty() {
            return;
        }
        let (x, y) = position;
        let mut e = Elem::text(x, y, text, font_size).with_fill_dyn(self.color);
        e.set_anchor(anchor);
        if outline.width > 0.0 && !outline.color.is_empty() {
            e.stroke = Some(outline.color.into());
            e.stroke_width = Some(outline.width);
        }
        self.elems.push(e);

        let w = approx_text_width(text, font_size);
        let (x1, x2) = match anchor {
            "start" => (x, x + w),
            "middle" => (x - w / 2.0, x + w / 2.0),
            "end" => (x - w, x),
            _ => (x, x + w),
        };
        self.bbox
            .extend(Some(x1), Some(y - font_size), Some(x2), Some(y));
    }

    fn push_text_column(
        &mut self,
        x: f64,
        anchor: &'static str,
        font_size: f64,
        lines: &[&str],
        oc: &str,
        ow: f64,
    ) {
        for (i, line) in lines.iter().enumerate() {
            if line.is_empty() {
                continue;
            }
            let y = 100.0 + (i as f64 - 1.5) * font_size;
            self.push_text(
                (x, y),
                anchor,
                font_size,
                line,
                TextOutline {
                    color: oc,
                    width: ow,
                },
            );
        }
    }

    pub fn build_control_point_labels(
        &mut self,
        opts: &MilSymbolOptions,
        slots: &BTreeMap<String, LabelSlot>,
    ) {
        let fields = &opts.text_fields;
        for (field, value) in [
            ("C", &fields.quantity),
            ("H", &fields.additional_information),
            ("H1", &fields.unlisted_point_information),
            ("T", &fields.unique_designation),
            ("T1", &fields.boundary_unique_identifier),
            ("V", &fields.type_),
            ("W", &fields.dtg),
            ("W1", &fields.dtg_period),
            ("X", &fields.altitude_depth),
            ("AP", &fields.target_number),
            ("Y", &fields.location),
        ] {
            if let (Some(LabelSlot(x, y, anchor, size)), Some(value)) = (slots.get(field), value) {
                self.push_text(
                    (*x, *y),
                    anchor.as_str(),
                    *size,
                    value,
                    TextOutline {
                        color: &opts.text_outline_color,
                        width: opts.text_outline_width,
                    },
                );
            }
        }
    }

    pub fn build_text_fields(&mut self, opts: &MilSymbolOptions, geom_bbox: &BBox) {
        let tf: &TextFields = &opts.text_fields;

        if !has_any_text(tf) {
            return;
        }

        let font_size = opts.text_font_size;
        let gap = 20.0;
        let oc = &opts.text_outline_color;
        let ow = opts.text_outline_width;

        if let Some(ref s) = tf.special_headquarters {
            self.push_text(
                (100.0, 103.0),
                "middle",
                45.0,
                s,
                TextOutline {
                    color: oc,
                    width: ow,
                },
            );
        }
        if let Some(ref s) = tf.engagement_bar_text {
            self.push_text(
                (100.0, geom_bbox.y1() - 30.0),
                "middle",
                font_size,
                s,
                TextOutline {
                    color: oc,
                    width: ow,
                },
            );
        }
        if let Some(ref s) = tf.quantity {
            self.push_text(
                (100.0, geom_bbox.y1() - 10.0),
                "middle",
                font_size,
                s,
                TextOutline {
                    color: oc,
                    width: ow,
                },
            );
        }
        if let Some(ref s) = tf.unlisted_point_information {
            self.push_text(
                (100.0, geom_bbox.y2() + 35.0),
                "middle",
                font_size,
                s,
                TextOutline {
                    color: oc,
                    width: ow,
                },
            );
        }
        if let Some(ref s) = tf.headquarters_element {
            self.push_text(
                (100.0, geom_bbox.y2() + 55.0),
                "middle",
                35.0,
                s,
                TextOutline {
                    color: oc,
                    width: ow,
                },
            );
        }

        let l1 = join(&tf.dtg, &tf.dtg_period);
        let l2 = join(&tf.altitude_depth, &tf.location);
        let l3 = join_many(&[
            &tf.type_,
            &tf.platform_type,
            &tf.equipment_teardown_time,
            &tf.common_identifier,
            &tf.installation_composition,
            &tf.installation_capacity,
            &tf.network_identifier,
        ]);
        let l4 = join_many(&[
            &tf.unique_designation,
            &tf.boundary_unique_identifier,
            &tf.controlling_headquarters,
        ]);
        let l5 = tf.speed.as_deref().unwrap_or_default();

        let r1 = tf.reinforced_reduced.as_deref().unwrap_or_default();
        let r2 = tf.staff_comments.as_deref().unwrap_or_default();
        let r4 = tf.higher_formation.as_deref().unwrap_or_default();
        let r5 = join_many(&[
            &tf.evaluation_rating,
            &tf.combat_effectiveness,
            &tf.signature_equipment,
            &tf.iff_sif,
            &tf.sigint_mobility,
        ]);

        let lx = geom_bbox.x1() - gap;
        let rx = geom_bbox.x2() + gap;

        self.push_text_column(lx, "end", font_size, &[&l1, &l2, &l3, &l4, l5], oc, ow);
        self.push_text_column(rx, "start", font_size, &[r1, r2, r4, &r5], oc, ow);

        if let Some(ref s) = tf.guarded_unit {
            self.push_text(
                (lx, geom_bbox.y1() - 10.0),
                "end",
                font_size,
                s,
                TextOutline {
                    color: oc,
                    width: ow,
                },
            );
        }
        if let Some(ref s) = tf.special_designator {
            self.push_text(
                (rx, geom_bbox.y2() + 20.0),
                "start",
                font_size,
                s,
                TextOutline {
                    color: oc,
                    width: ow,
                },
            );
        }
    }
}

fn has_any_text(tf: &TextFields) -> bool {
    tf.quantity.is_some()
        || tf.reinforced_reduced.is_some()
        || tf.staff_comments.is_some()
        || tf.evaluation_rating.is_some()
        || tf.combat_effectiveness.is_some()
        || tf.signature_equipment.is_some()
        || tf.higher_formation.is_some()
        || tf.iff_sif.is_some()
        || tf.sigint_mobility.is_some()
        || tf.unique_designation.is_some()
        || tf.type_.is_some()
        || tf.dtg.is_some()
        || tf.dtg_period.is_some()
        || tf.altitude_depth.is_some()
        || tf.location.is_some()
        || tf.speed.is_some()
        || tf.special_headquarters.is_some()
        || tf.engagement_bar_text.is_some()
        || tf.unlisted_point_information.is_some()
        || tf.boundary_unique_identifier.is_some()
        || tf.controlling_headquarters.is_some()
        || tf.platform_type.is_some()
        || tf.equipment_teardown_time.is_some()
        || tf.common_identifier.is_some()
        || tf.installation_capacity.is_some()
        || tf.network_identifier.is_some()
        || tf.headquarters_element.is_some()
        || tf.installation_composition.is_some()
        || tf.guarded_unit.is_some()
        || tf.special_designator.is_some()
}

fn join(a: &Option<String>, b: &Option<String>) -> String {
    match (a, b) {
        (Some(a), Some(b)) if !a.is_empty() && !b.is_empty() => format!("{a}/{b}"),
        (Some(a), _) => a.clone(),
        (_, Some(b)) => b.clone(),
        _ => String::new(),
    }
}

fn join_many(parts: &[&Option<String>]) -> String {
    let mut out = String::new();
    for p in parts {
        if let Some(s) = p.as_deref() {
            if s.is_empty() {
                continue;
            }
            if !out.is_empty() {
                out.push('/');
            }
            out.push_str(s);
        }
    }
    out
}
