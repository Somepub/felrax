//! Geometry handling for the plugin system.

use super::{
    PluginColor, PluginError, PluginFeature, PluginGeometry, PluginLineStyle, PluginMapObject,
    PluginMapPayload, PluginMarkerRoute, PluginPoint, PluginStyle, plugin_error,
};
use crate::{
    felrax_message::{
        Circle, Dot, Drawing, Feature, LineStyle, MarkerRoute, MilGraphic, MilSymbol, PhosphorIcon,
        Point, Rectangle, Rgba, Style, Text, drawing, feature,
    },
    group::display_group_id,
    map::{MapObjectInfo, MapObjectPayload, MapSymbolSize},
};

pub(super) fn same_object_content(left: &PluginMapObject, right: &PluginMapObject) -> bool {
    let mut left = left.clone();
    let mut right = right.clone();
    left.revision = 0;
    right.revision = 0;
    left == right
}

pub(super) fn map_object_from_info(
    info: &MapObjectInfo,
    owner_plugin_id: Option<String>,
) -> Result<PluginMapObject, PluginError> {
    let payload = match &info.payload {
        MapObjectPayload::Feature(feature) => PluginMapPayload::Feature {
            feature: PluginFeature::from_feature(feature)?,
        },
        MapObjectPayload::Pli(pli) | MapObjectPayload::SelfMarker(pli) => PluginMapPayload::Pli {
            callsign: pli.callsign.clone(),
            position: pli
                .pos
                .as_ref()
                .map(PluginPoint::from)
                .ok_or_else(|| plugin_error("invalidMapObject", "PLI has no position"))?,
            self_marker: matches!(info.payload, MapObjectPayload::SelfMarker(_)),
        },
    };
    Ok(PluginMapObject {
        id: info.object_id.clone(),
        revision: 0,
        created_at: info.created_at,
        updated_at: info.updated_at,
        received_at: info.last_report_at(),
        sender_uid: info.sender_uid.clone(),
        groups: info.groups.iter().map(|id| display_group_id(*id)).collect(),
        internal: info.internal,
        owner_plugin_id,
        payload,
    })
}

impl PluginFeature {
    pub fn to_feature(&self) -> Result<Feature, PluginError> {
        if self.id.trim().is_empty() {
            return Err(plugin_error("invalidMapObject", "feature ID is required"));
        }
        if let Some(position) = self.position {
            validate_point(position)?;
        }
        if let Some(style) = self.style.as_ref()
            && (!style.stroke.is_finite()
                || !style.size.is_finite()
                || style.stroke < 0.0
                || style.size < 0.0)
        {
            return Err(plugin_error(
                "invalidMapObject",
                "style stroke and size must be finite and non-negative",
            ));
        }
        let geometry = match &self.geometry {
            PluginGeometry::Dot => feature::Geom::Dot(Dot {}),
            PluginGeometry::Rectangle { width_m, height_m } => {
                validate_positive(*width_m, "rectangle width")?;
                validate_positive(*height_m, "rectangle height")?;
                feature::Geom::Rectangle(Rectangle {
                    width_m: *width_m,
                    height_m: *height_m,
                })
            }
            PluginGeometry::Circle { radius_m } => {
                validate_positive(*radius_m, "circle radius")?;
                feature::Geom::Circle(Circle {
                    radius_m: *radius_m,
                })
            }
            PluginGeometry::Ellipse {
                width_m,
                height_m,
                rotation_degrees,
            } => {
                validate_positive(*width_m, "ellipse width")?;
                validate_positive(*height_m, "ellipse height")?;
                if !rotation_degrees.is_finite() {
                    return Err(plugin_error(
                        "invalidMapObject",
                        "ellipse rotation must be finite",
                    ));
                }
                feature::Geom::Drawing(Drawing {
                    kind: drawing::Kind::Ellipse as i32,
                    width_m: *width_m,
                    height_m: *height_m,
                    rotation_degrees: *rotation_degrees,
                    points: Vec::new(),
                })
            }
            PluginGeometry::Shape { points } => {
                validate_drawing_points(points, 3)?;
                feature::Geom::Drawing(Drawing {
                    kind: drawing::Kind::Shape as i32,
                    width_m: 0.0,
                    height_m: 0.0,
                    rotation_degrees: 0.0,
                    points: points.iter().copied().map(Point::from).collect(),
                })
            }
            PluginGeometry::Freehand { points } => {
                validate_drawing_points(points, 2)?;
                feature::Geom::Drawing(Drawing {
                    kind: drawing::Kind::Freehand as i32,
                    width_m: 0.0,
                    height_m: 0.0,
                    rotation_degrees: 0.0,
                    points: points.iter().copied().map(Point::from).collect(),
                })
            }
            PluginGeometry::Line { points } => {
                if points.len() != 2 {
                    return Err(plugin_error(
                        "invalidMapObject",
                        "line drawings require exactly two points",
                    ));
                }
                validate_drawing_points(points, 2)?;
                feature::Geom::Drawing(Drawing {
                    kind: drawing::Kind::Line as i32,
                    width_m: 0.0,
                    height_m: 0.0,
                    rotation_degrees: 0.0,
                    points: points.iter().copied().map(Point::from).collect(),
                })
            }
            PluginGeometry::DottedLine { points } => {
                validate_drawing_points(points, 2)?;
                feature::Geom::Drawing(Drawing {
                    kind: drawing::Kind::Freehand as i32,
                    width_m: 0.0,
                    height_m: 0.0,
                    rotation_degrees: 0.0,
                    points: points.iter().copied().map(Point::from).collect(),
                })
            }
            PluginGeometry::Text { value, size } => feature::Geom::Text(Text {
                value: value.clone(),
                size: *size,
            }),
            PluginGeometry::MilSymbol {
                sidc,
                text_fields,
                outline,
            } => feature::Geom::Milsymbol(MilSymbol {
                outline: *outline,
                sidc: sidc.clone(),
                text_fields: text_fields.clone().into_iter().collect(),
            }),
            PluginGeometry::MilGraphic {
                sidc,
                control_points,
                route,
                drawing_resolution,
                width,
            } => {
                for point in control_points {
                    validate_point(*point)?;
                }
                feature::Geom::Milgraphic(MilGraphic {
                    route: route.as_ref().map(|route| MarkerRoute {
                        marker_uid: route.marker_uid.clone(),
                        speed_kmh: route.speed_kmh,
                    }),
                    drawing_resolution: drawing_resolution.unwrap_or_default(),
                    width: width.unwrap_or_default(),
                    sidc: sidc.clone(),
                    control_points: control_points.iter().copied().map(Point::from).collect(),
                })
            }
            PluginGeometry::PhosphorIcon {
                name,
                label,
                label_color,
                label_size,
                size_points,
            } => feature::Geom::PhosphorIcon(PhosphorIcon {
                name: name.clone(),
                label: label.clone(),
                label_rgba: label_color.map(Rgba::from),
                label_size: *label_size,
                size_points: MapSymbolSize::resolve_phosphor_icon_size_points(*size_points),
            }),
        };
        let style = if matches!(&self.geometry, PluginGeometry::DottedLine { .. }) {
            let mut style = self.style.as_ref().map(Style::from).unwrap_or_default();
            style.line_style = LineStyle::Dotted as i32;
            Some(style)
        } else {
            self.style.as_ref().map(Style::from)
        };
        Ok(Feature {
            uid: self.id.clone(),
            style,
            pos: self.position.map(Point::from),
            geom: Some(geometry),
        })
    }

    pub fn from_feature(feature: &Feature) -> Result<Self, PluginError> {
        let geometry = match feature
            .geom
            .as_ref()
            .ok_or_else(|| plugin_error("invalidMapObject", "feature has no geometry"))?
        {
            feature::Geom::Dot(_) => PluginGeometry::Dot,
            feature::Geom::Rectangle(value) => PluginGeometry::Rectangle {
                width_m: value.width_m,
                height_m: value.height_m,
            },
            feature::Geom::Circle(value) => PluginGeometry::Circle {
                radius_m: value.radius_m,
            },
            feature::Geom::Drawing(value) => {
                let kind = drawing::Kind::try_from(value.kind).map_err(|_| {
                    plugin_error("unsupportedMapObject", "unknown drawing geometry kind")
                })?;
                match kind {
                    drawing::Kind::Ellipse => PluginGeometry::Ellipse {
                        width_m: value.width_m,
                        height_m: value.height_m,
                        rotation_degrees: value.rotation_degrees,
                    },
                    drawing::Kind::Shape => PluginGeometry::Shape {
                        points: value.points.iter().map(PluginPoint::from).collect(),
                    },
                    drawing::Kind::Freehand
                        if feature
                            .style
                            .as_ref()
                            .is_some_and(|style| style.line_style == LineStyle::Dotted as i32) =>
                    {
                        PluginGeometry::DottedLine {
                            points: value.points.iter().map(PluginPoint::from).collect(),
                        }
                    }
                    drawing::Kind::Freehand => PluginGeometry::Freehand {
                        points: value.points.iter().map(PluginPoint::from).collect(),
                    },
                    drawing::Kind::Line => PluginGeometry::Line {
                        points: value.points.iter().map(PluginPoint::from).collect(),
                    },
                    drawing::Kind::Unspecified => {
                        return Err(plugin_error(
                            "unsupportedMapObject",
                            "unknown drawing geometry kind",
                        ));
                    }
                }
            }
            feature::Geom::Text(value) => PluginGeometry::Text {
                value: value.value.clone(),
                size: value.size,
            },
            feature::Geom::Milsymbol(value) => PluginGeometry::MilSymbol {
                sidc: value.sidc.clone(),
                text_fields: value.text_fields.clone().into_iter().collect(),
                outline: value.outline,
            },
            feature::Geom::Milgraphic(value) => PluginGeometry::MilGraphic {
                drawing_resolution: (value.drawing_resolution > 0.0)
                    .then_some(value.drawing_resolution),
                width: (value.width > 0.0).then_some(value.width),
                sidc: value.sidc.clone(),
                control_points: value.control_points.iter().map(PluginPoint::from).collect(),
                route: value.route.as_ref().map(|route| PluginMarkerRoute {
                    marker_uid: route.marker_uid.clone(),
                    speed_kmh: route.speed_kmh,
                }),
            },
            feature::Geom::PhosphorIcon(value) => PluginGeometry::PhosphorIcon {
                name: value.name.clone(),
                label: value.label.clone(),
                label_color: value.label_rgba.as_ref().map(PluginColor::from),
                label_size: value.label_size,
                size_points: MapSymbolSize::resolve_phosphor_icon_size_points(value.size_points),
            },
            feature::Geom::Image(_) => {
                return Err(plugin_error(
                    "unsupportedMapObject",
                    "image features are not supported by the plugin map-object API",
                ));
            }
        };
        Ok(Self {
            id: feature.uid.clone(),
            position: feature.pos.as_ref().map(PluginPoint::from),
            style: feature.style.as_ref().map(PluginStyle::from),
            geometry,
        })
    }
}

fn validate_drawing_points(points: &[PluginPoint], minimum: usize) -> Result<(), PluginError> {
    if points.len() < minimum {
        return Err(plugin_error(
            "invalidMapObject",
            format!("drawing requires at least {minimum} points"),
        ));
    }
    for point in points {
        validate_point(*point)?;
    }
    Ok(())
}

fn validate_point(point: PluginPoint) -> Result<(), PluginError> {
    if point.lat.is_finite()
        && (-90.0..=90.0).contains(&point.lat)
        && point.lon.is_finite()
        && (-180.0..=180.0).contains(&point.lon)
    {
        Ok(())
    } else {
        Err(plugin_error(
            "invalidMapObject",
            "coordinates must contain a valid latitude and longitude",
        ))
    }
}

fn validate_positive(value: f64, label: &str) -> Result<(), PluginError> {
    if value.is_finite() && value > 0.0 {
        Ok(())
    } else {
        Err(plugin_error(
            "invalidMapObject",
            format!("{label} must be finite and greater than zero"),
        ))
    }
}

impl From<PluginPoint> for Point {
    fn from(value: PluginPoint) -> Self {
        Self {
            lat: value.lat,
            lon: value.lon,
        }
    }
}

impl From<&Point> for PluginPoint {
    fn from(value: &Point) -> Self {
        Self {
            lat: value.lat,
            lon: value.lon,
        }
    }
}

impl From<PluginColor> for Rgba {
    fn from(value: PluginColor) -> Self {
        Self {
            r: value.r,
            g: value.g,
            b: value.b,
            a: value.a,
        }
    }
}

impl From<&Rgba> for PluginColor {
    fn from(value: &Rgba) -> Self {
        Self {
            r: value.r,
            g: value.g,
            b: value.b,
            a: value.a,
        }
    }
}

impl From<&PluginStyle> for Style {
    fn from(value: &PluginStyle) -> Self {
        Self {
            rgba: value.color.map(Rgba::from),
            stroke: value.stroke,
            size: value.size,
            fill: value.fill,
            fill_rgba: value.fill_color.map(Rgba::from),
            line_style: match value.line_style {
                PluginLineStyle::Solid => LineStyle::Solid,
                PluginLineStyle::Dashed => LineStyle::Dashed,
                PluginLineStyle::Dotted => LineStyle::Dotted,
                PluginLineStyle::DashDot => LineStyle::DashDot,
            } as i32,
        }
    }
}

impl From<&Style> for PluginStyle {
    fn from(value: &Style) -> Self {
        Self {
            line_style: match LineStyle::try_from(value.line_style).unwrap_or(LineStyle::Solid) {
                LineStyle::Solid => PluginLineStyle::Solid,
                LineStyle::Dashed => PluginLineStyle::Dashed,
                LineStyle::Dotted => PluginLineStyle::Dotted,
                LineStyle::DashDot => PluginLineStyle::DashDot,
            },
            color: value.rgba.as_ref().map(PluginColor::from),
            stroke: value.stroke,
            size: value.size,
            fill: value.fill,
            fill_color: value.fill_rgba.as_ref().map(PluginColor::from),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dotted_line_uses_typed_style() {
        let feature = PluginFeature {
            id: "route".to_owned(),
            position: None,
            style: None,
            geometry: PluginGeometry::DottedLine {
                points: vec![
                    PluginPoint {
                        lat: 59.3,
                        lon: 24.6,
                    },
                    PluginPoint {
                        lat: 59.4,
                        lon: 24.7,
                    },
                ],
            },
        };

        let wire_feature = feature.to_feature().expect("valid dotted line");
        assert_eq!(
            wire_feature
                .style
                .as_ref()
                .expect("dotted line style")
                .line_style,
            LineStyle::Dotted as i32
        );
        assert_eq!(
            PluginFeature::from_feature(&wire_feature)
                .expect("round-tripped dotted line")
                .style
                .expect("dotted line style")
                .line_style,
            PluginLineStyle::Dotted
        );
    }
}
