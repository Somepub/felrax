use crate::milgraphics::reference::core::geometry::create_semicircle;
use crate::milgraphics::reference::core::turf;
use crate::milgraphics::reference::graphics::base::line_with;
use crate::milgraphics::reference::graphics::simple_lines::{as_drawn_graphics, both_ends_labels};
use crate::milgraphics::reference::name::Name;
use crate::milgraphics::reference::types::{Drawn, Geom, Options};

const DOME_STEPS: usize = 48;

pub fn graphics(name: Name, base: &Geom, opts: &Options) -> Drawn {
    match name {
        Name::MineCluster => mine_cluster_graphics(base),
        _ => as_drawn_graphics(name, base, opts),
    }
}

pub fn labels(name: Name, base: &Geom, opts: &Options) -> Drawn {
    both_ends_labels(name, base, opts)
}

fn mine_cluster_graphics(base: &Geom) -> Drawn {
    let line = line_with(base, 1)?;
    let (start, end) = (line[0], line[line.len() - 1]);
    let dome = create_semicircle(
        start,
        end,
        turf::bearing(start, end),
        turf::distance(start, end) / 2.0,
        DOME_STEPS,
        true,
    )?;
    Ok(Geom::MultiLineString(vec![vec![start, end], dome]))
}
