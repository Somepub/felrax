use crate::util::bbox::BBox;

use super::types::{Affiliation, Dimension};

pub enum Shape {
    Path(&'static str),
    Circle(f64, f64, f64),
}

pub struct BaseGeom {
    pub shape: Shape,
    pub bbox: BBox,
}

pub fn base_geom(dim: Dimension, aff: Affiliation) -> BaseGeom {
    use Affiliation::*;
    use Dimension::*;

    match (dim, aff) {
        (Air, Hostile) => BaseGeom {
            shape: Shape::Path("M 45,150 L45,70 100,20 155,70 155,150"),
            bbox: BBox::new(45.0, 20.0, 155.0, 150.0),
        },
        (Air, Friend) => BaseGeom {
            shape: Shape::Path("M 155,150 C 155,50 115,30 100,30 85,30 45,50 45,150"),
            bbox: BBox::new(45.0, 30.0, 155.0, 150.0),
        },
        (Air, Neutral) => BaseGeom {
            shape: Shape::Path("M 45,150 L 45,30 155,30 155,150"),
            bbox: BBox::new(45.0, 30.0, 155.0, 150.0),
        },
        (Air, Unknown) => BaseGeom {
            shape: Shape::Path("M 65,150 c -55,0 -50,-90 0,-90 0,-50 70,-50 70,0 50,0 55,90 0,90"),
            bbox: BBox::new(25.0, 20.0, 175.0, 150.0),
        },
        (Ground, Hostile) | (Sea, Hostile) => BaseGeom {
            shape: Shape::Path("M 100,28 L172,100 100,172 28,100 100,28 Z"),
            bbox: BBox::new(28.0, 28.0, 172.0, 172.0),
        },
        (Ground, Friend) => BaseGeom {
            shape: Shape::Path("M25,50 l150,0 0,100 -150,0 z"),
            bbox: BBox::new(25.0, 50.0, 175.0, 150.0),
        },
        (Ground, Neutral) | (Sea, Neutral) => BaseGeom {
            shape: Shape::Path("M45,45 l110,0 0,110 -110,0 z"),
            bbox: BBox::new(45.0, 45.0, 155.0, 155.0),
        },
        (Ground, Unknown) | (Sea, Unknown) => BaseGeom {
            shape: Shape::Path(
                "M63,63 C63,20 137,20 137,63 C180,63 180,137 137,137 \
                 C137,180 63,180 63,137 C20,137 20,63 63,63 Z",
            ),
            bbox: BBox::new(30.75, 30.75, 169.25, 169.25),
        },
        (Sea, Friend) => BaseGeom {
            shape: Shape::Circle(100.0, 100.0, 60.0),
            bbox: BBox::new(40.0, 40.0, 160.0, 160.0),
        },
        (Subsurface, Hostile) => BaseGeom {
            shape: Shape::Path("M45,50 L45,130 100,180 155,130 155,50"),
            bbox: BBox::new(45.0, 50.0, 155.0, 180.0),
        },
        (Subsurface, Friend) => BaseGeom {
            shape: Shape::Path("m 45,50 c 0,100 40,120 55,120 15,0 55,-20 55,-120"),
            bbox: BBox::new(45.0, 50.0, 155.0, 170.0),
        },
        (Subsurface, Neutral) => BaseGeom {
            shape: Shape::Path("M45,50 L45,170 155,170 155,50"),
            bbox: BBox::new(45.0, 50.0, 155.0, 170.0),
        },
        (Subsurface, Unknown) => BaseGeom {
            shape: Shape::Path("m 65,50 c -55,0 -50,90 0,90 0,50 70,50 70,0 50,0 55,-90 0,-90"),
            bbox: BBox::new(25.0, 50.0, 175.0, 180.0),
        },
        (LandDismountedIndividual, Hostile) => BaseGeom {
            shape: Shape::Path("M 100,28 L172,100 100,172 28,100 100,28 Z"),
            bbox: BBox::new(28.0, 28.0, 172.0, 172.0),
        },
        (LandDismountedIndividual, Friend) => BaseGeom {
            shape: Shape::Path("m 100,45 55,25 0,60 -55,25 -55,-25 0,-60 z"),
            bbox: BBox::new(45.0, 45.0, 155.0, 155.0),
        },
        (LandDismountedIndividual, Neutral) => BaseGeom {
            shape: Shape::Path("M45,45 l110,0 0,110 -110,0 z"),
            bbox: BBox::new(45.0, 45.0, 155.0, 155.0),
        },
        (LandDismountedIndividual, Unknown) => BaseGeom {
            shape: Shape::Path(
                "M63,63 C63,20 137,20 137,63 C180,63 180,137 137,137 \
                 C137,180 63,180 63,137 C20,137 20,63 63,63 Z",
            ),
            bbox: BBox::new(30.75, 30.75, 169.25, 169.25),
        },
    }
}

pub fn position_marker_geom() -> BaseGeom {
    BaseGeom {
        shape: Shape::Circle(100.0, 100.0, 15.0),
        bbox: BBox::new(85.0, 85.0, 115.0, 115.0),
    }
}
