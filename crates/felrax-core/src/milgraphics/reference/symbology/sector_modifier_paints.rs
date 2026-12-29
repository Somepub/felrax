use crate::milgraphics::reference::symbology::label_fit::{LINE_HEIGHT, fit_label_scale};
use crate::milgraphics::reference::symbology::paint_functions::{centered_label, scale_of};
use crate::milgraphics::reference::symbology::style::{BASE_FONT_SIZE_PX, FONT};
use crate::milgraphics::reference::types::{Context, Feature, Paint};

pub fn sector_modifier_label_paint(
    literal: Option<&'static str>,
    feature: &Feature,
    context: &Context,
) -> Vec<Paint> {
    let (Some(at), Some(literal)) = (feature.geometry.as_point(), literal) else {
        return Vec::new();
    };
    let desired = scale_of(feature, context);
    let scale = fit_label_scale(feature, context, at, &[literal], FONT, desired, 0.0);
    let height = BASE_FONT_SIZE_PX * LINE_HEIGHT * scale * context.resolution;
    let top = at[1] + height / 2.0;
    vec![centered_label(
        [at[0], top - height / 2.0],
        literal,
        FONT,
        scale,
        None,
    )]
}
