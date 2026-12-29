use crate::milgraphics::reference::core::geometry::{
    create_arrow_head_polygon, passage_line_graphic, unit_vector,
};
use crate::milgraphics::reference::core::js::truthy_or;
use crate::milgraphics::reference::graphics::base::{line_of, line_with};
use crate::milgraphics::reference::name::Name;
use crate::milgraphics::reference::types::{Drawn, Geom, Options};

pub fn as_drawn_graphics(_name: Name, base: &Geom, _opts: &Options) -> Drawn {
    line_with(base, 1).map(|line| Geom::LineString(line.to_vec()))
}

pub fn both_ends_labels(_name: Name, base: &Geom, _opts: &Options) -> Drawn {
    line_with(base, 1).map(|line| Geom::MultiPoint(vec![line[0], line[line.len() - 1]]))
}

pub fn first_point_labels(_name: Name, base: &Geom, _opts: &Options) -> Drawn {
    line_with(base, 1).map(|line| Geom::MultiPoint(vec![line[0]]))
}

pub fn no_labels(_name: Name, _base: &Geom, _opts: &Options) -> Drawn {
    Ok(Geom::MultiPoint(Vec::new()))
}

pub fn every_point_labels(_name: Name, base: &Geom, _opts: &Options) -> Drawn {
    line_of(base).map(|line| Geom::MultiPoint(line.to_vec()))
}

pub fn single_run_graphics(_name: Name, base: &Geom, _opts: &Options) -> Drawn {
    line_with(base, 2).map(|line| Geom::MultiLineString(vec![line.to_vec()]))
}

pub fn first_leg_graphics(_name: Name, base: &Geom, _opts: &Options) -> Drawn {
    line_of(base).map(|line| Geom::LineString(line.iter().copied().take(2).collect()))
}

pub fn passage_lane_graphics(_name: Name, base: &Geom, opts: &Options) -> Drawn {
    passage_line_graphic(line_of(base)?, truthy_or(opts.size, 20.0)).map(Geom::MultiLineString)
}

pub fn ferry_crossing_graphics(_name: Name, base: &Geom, opts: &Options) -> Drawn {
    let line = line_with(base, 2)?;
    let size = truthy_or(opts.size, 20.0);
    let (p0, p1) = (line[0], line[1]);
    Ok(Geom::Collection(vec![
        base.clone(),
        Geom::Polygon(create_arrow_head_polygon(p0, unit_vector(p1, p0), size)),
        Geom::Polygon(create_arrow_head_polygon(p1, unit_vector(p0, p1), size)),
    ]))
}
