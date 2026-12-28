//! Registry handling for the military graphics renderer.

use super::{BBox, Cp, MilGraphicOptions};
use crate::milgraphics::graphics;

pub type DrawFn = fn(&[Cp], &MilGraphicOptions, &mut String, &mut BBox);

pub fn lookup(sidc: &str) -> Option<DrawFn> {
    let s = sidc.to_ascii_uppercase().replace('*', "-").replace(' ', "");
    let s = s.as_str();
    match s {
        "FELRAX:SURVEY" => Some(graphics::points::survey_point),
        "FELRAX:DELIVERY" => Some(graphics::points::delivery_point),
        "FELRAX:INSPECTION" => Some(graphics::points::inspection_point),
        "FELRAX:EMERGENCY" => Some(graphics::points::emergency_point),
        s if s.starts_with("GFGPGLP") => Some(graphics::lines::phase_line),
        s if s.starts_with("GFGPGLFC") => Some(graphics::lines::final_coord_line),
        s if s.starts_with("GFGPGLF") => Some(graphics::lines::flot),
        s if s.starts_with("GFGPGLC") => Some(graphics::lines::line_of_contact),
        s if s.starts_with("GFGPGLLD") => Some(graphics::lines::line_of_departure),
        s if s.starts_with("GFGPGLL") => Some(graphics::lines::limit_of_advance),
        s if s.starts_with("GFGPAAA") => Some(graphics::lines::axis_of_advance),
        s if s.starts_with("GFGPDAT") => Some(graphics::lines::direction_of_attack),
        s if s.starts_with("GFGPGLB") => Some(graphics::lines::boundary),
        s if s.starts_with("GFGPGAA") => Some(graphics::areas::assembly_area),
        s if s.starts_with("GFGPGAE") => Some(graphics::areas::engagement_area),
        s if s.starts_with("GFGPGAF") => Some(graphics::areas::fortified_area),
        s if s.starts_with("GFGPGAD") => Some(graphics::areas::drop_zone),
        s if s.starts_with("GFGPGAX") => Some(graphics::areas::extraction_zone),
        s if s.starts_with("GFGPGAL") => Some(graphics::areas::landing_zone),
        s if s.starts_with("GFGPGAP") => Some(graphics::areas::pickup_zone),
        s if s.starts_with("GFGPOAZ") => Some(graphics::areas::obstacle_zone),
        s if s.starts_with("GFGPPT") => Some(graphics::points::target),
        s if s.starts_with("GFGPPOI") => Some(graphics::points::point_of_interest),
        s if s.starts_with("GFGPNB") => Some(graphics::points::cbrn_point),
        _ => None,
    }
}
