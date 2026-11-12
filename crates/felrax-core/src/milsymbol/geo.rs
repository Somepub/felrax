//! Geo handling for the military symbol renderer.

use crate::bbox::BBox;

use super::{Affiliation, Dimension, tables};

pub enum Shape {
    Path(&'static str),
    Circle(f64, f64, f64),
}

pub struct BaseGeom {
    pub shape: Shape,
    pub bbox: BBox,
}

fn bbox(values: [f64; 4]) -> BBox {
    BBox::new(values[0], values[1], values[2], values[3])
}

pub fn base_geom(dim: Dimension, aff: Affiliation) -> BaseGeom {
    let geometry = tables::frame_geometry(dim, aff);
    let shape = match geometry.shape.as_str() {
        "path" => Shape::Path(
            geometry
                .path
                .as_deref()
                .expect("embedded milsymbol path geometry must contain a path"),
        ),
        "circle" => {
            let [cx, cy, radius] = geometry
                .circle
                .expect("embedded milsymbol circle geometry must contain a circle");
            Shape::Circle(cx, cy, radius)
        }
        _ => panic!("embedded milsymbol geometry has an unsupported shape"),
    };

    BaseGeom {
        shape,
        bbox: bbox(geometry.bbox),
    }
}

pub fn position_marker_geom() -> BaseGeom {
    let geometry = tables::position_marker_geometry();
    let [cx, cy, radius] = geometry.circle;
    BaseGeom {
        shape: Shape::Circle(cx, cy, radius),
        bbox: bbox(geometry.bbox),
    }
}
