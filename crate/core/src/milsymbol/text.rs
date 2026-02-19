use super::bbox::BBox;
use super::render::Elem;
use super::{MilSymbolOptions, TextFields};

fn approx_text_width(text: &str, font_size: f64) -> f64 {
    if text.is_empty() {
        0.0
    } else {
        (text.chars().count() as f64) * font_size * 0.62
    }
}

fn push_text(
    elems: &mut Vec<Elem>,
    bbox: &mut BBox,
    x: f64,
    y: f64,
    anchor: &'static str,
    font_size: f64,
    color: &str,
    text: &str,
    outline_color: &str,
    outline_width: f64,
) {
    if text.is_empty() || color.is_empty() {
        return;
    }
    let mut e = Elem::text(x, y, text, font_size);
    if let super::render::Tag::Text { anchor: a, .. } = &mut e.tag {
        *a = anchor;
    }
    e.fill_dyn = Some(color.into());
    if outline_width > 0.0 && !outline_color.is_empty() {
        e.stroke = Some(outline_color.into());
        e.stroke_width = Some(outline_width);
    }
    elems.push(e);

    let w = approx_text_width(text, font_size);
    let x1 = match anchor {
        "start" => x,
        "middle" => x - w / 2.0,
        "end" => x - w,
        _ => x,
    };
    let x2 = match anchor {
        "start" => x + w,
        "middle" => x + w / 2.0,
        "end" => x,
        _ => x + w,
    };

    bbox.merge_opt(Some(x1), Some(y - font_size), Some(x2), Some(y));
}

fn join2(a: &Option<String>, b: &Option<String>) -> String {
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

pub fn build_text_fields(
    opts: &MilSymbolOptions,
    geom_bbox: &BBox,
    frame_col: &str,
    elems: &mut Vec<Elem>,
    bbox: &mut BBox,
) {
    let tf: &TextFields = &opts.text_fields;

    let has_any = tf.quantity.is_some()
        || tf.reinforced_reduced.is_some()
        || tf.staff_comments.is_some()
        || tf.additional_information.is_some()
        || tf.evaluation_rating.is_some()
        || tf.combat_effectiveness.is_some()
        || tf.signature_equipment.is_some()
        || tf.higher_formation.is_some()
        || tf.hostile.is_some()
        || tf.iff_sif.is_some()
        || tf.sigint.is_some()
        || tf.unique_designation.is_some()
        || tf.type_.is_some()
        || tf.dtg.is_some()
        || tf.altitude_depth.is_some()
        || tf.location.is_some()
        || tf.speed.is_some()
        || tf.special_headquarters.is_some()
        || tf.platform_type.is_some()
        || tf.equipment_teardown_time.is_some()
        || tf.common_identifier.is_some()
        || tf.auxiliary_equipment_indicator.is_some()
        || tf.headquarters_element.is_some()
        || tf.installation_composition.is_some()
        || tf.guarded_unit.is_some()
        || tf.special_designator.is_some();

    if !has_any {
        return;
    }

    #[cfg(target_os = "android")]
    let font_size = 28.0;
    #[cfg(not(target_os = "android"))]
    let font_size = 48.0;
    let gap = 20.0;
    let oc = &opts.text_outline_color;
    let ow = opts.text_outline_width;

    if let Some(ref s) = tf.special_headquarters {
        push_text(
            elems, bbox, 100.0, 103.0, "middle", 45.0, frame_col, s, oc, ow,
        );
    }

    if let Some(ref s) = tf.quantity {
        push_text(
            elems,
            bbox,
            100.0,
            geom_bbox.y1 - 10.0,
            "middle",
            font_size,
            frame_col,
            s,
            oc,
            ow,
        );
    }

    if let Some(ref s) = tf.headquarters_element {
        push_text(
            elems,
            bbox,
            100.0,
            geom_bbox.y2 + 35.0,
            "middle",
            35.0,
            frame_col,
            s,
            oc,
            ow,
        );
    }

    let l1 = tf.dtg.clone().unwrap_or_default();
    let l2 = join2(&tf.altitude_depth, &tf.location);
    let l3 = join_many(&[
        &tf.type_,
        &tf.platform_type,
        &tf.equipment_teardown_time,
        &tf.common_identifier,
        &tf.installation_composition,
    ]);
    let l4 = tf.unique_designation.clone().unwrap_or_default();
    let l5 = tf.speed.clone().unwrap_or_default();

    let r1 = tf.reinforced_reduced.clone().unwrap_or_default();
    let r2 = tf.staff_comments.clone().unwrap_or_default();
    let r3 = join2(&tf.additional_information, &tf.common_identifier);
    let r4 = tf.higher_formation.clone().unwrap_or_default();
    let r5 = join_many(&[
        &tf.evaluation_rating,
        &tf.combat_effectiveness,
        &tf.signature_equipment,
        &tf.hostile,
        &tf.iff_sif,
    ]);

    let lx = geom_bbox.x1 - gap;
    let rx = geom_bbox.x2 + gap;

    push_text(
        elems,
        bbox,
        lx,
        100.0 - 1.5 * font_size,
        "end",
        font_size,
        frame_col,
        &l1,
        oc,
        ow,
    );
    push_text(
        elems,
        bbox,
        lx,
        100.0 - 0.5 * font_size,
        "end",
        font_size,
        frame_col,
        &l2,
        oc,
        ow,
    );
    push_text(
        elems,
        bbox,
        lx,
        100.0 + 0.5 * font_size,
        "end",
        font_size,
        frame_col,
        &l3,
        oc,
        ow,
    );
    push_text(
        elems,
        bbox,
        lx,
        100.0 + 1.5 * font_size,
        "end",
        font_size,
        frame_col,
        &l4,
        oc,
        ow,
    );
    push_text(
        elems,
        bbox,
        lx,
        100.0 + 2.5 * font_size,
        "end",
        font_size,
        frame_col,
        &l5,
        oc,
        ow,
    );

    push_text(
        elems,
        bbox,
        rx,
        100.0 - 1.5 * font_size,
        "start",
        font_size,
        frame_col,
        &r1,
        oc,
        ow,
    );
    push_text(
        elems,
        bbox,
        rx,
        100.0 - 0.5 * font_size,
        "start",
        font_size,
        frame_col,
        &r2,
        oc,
        ow,
    );
    push_text(
        elems,
        bbox,
        rx,
        100.0 + 0.5 * font_size,
        "start",
        font_size,
        frame_col,
        &r3,
        oc,
        ow,
    );
    push_text(
        elems,
        bbox,
        rx,
        100.0 + 1.5 * font_size,
        "start",
        font_size,
        frame_col,
        &r4,
        oc,
        ow,
    );
    push_text(
        elems,
        bbox,
        rx,
        100.0 + 2.5 * font_size,
        "start",
        font_size,
        frame_col,
        &r5,
        oc,
        ow,
    );

    if let Some(ref s) = tf.auxiliary_equipment_indicator {
        push_text(
            elems,
            bbox,
            geom_bbox.x2 + gap,
            geom_bbox.y1 - 10.0,
            "start",
            font_size,
            frame_col,
            s,
            oc,
            ow,
        );
    }
    if let Some(ref s) = tf.guarded_unit {
        push_text(
            elems,
            bbox,
            geom_bbox.x1 - gap,
            geom_bbox.y1 - 10.0,
            "end",
            font_size,
            frame_col,
            s,
            oc,
            ow,
        );
    }
    if let Some(ref s) = tf.special_designator {
        push_text(
            elems,
            bbox,
            geom_bbox.x2 + gap,
            geom_bbox.y2 + 20.0,
            "start",
            font_size,
            frame_col,
            s,
            oc,
            ow,
        );
    }
}
