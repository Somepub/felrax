use super::TakCotParser;
use crate::{felrax_message::Point, map::VehicleModelIdentity};

#[derive(Debug)]
pub(super) enum TakShape {
    Circle(f64),
    Ellipse {
        width: f64,
        height: f64,
        rotation_degrees: f64,
    },
    Rectangle {
        width: f64,
        height: f64,
    },
    Drawing(Vec<Point>),
}

impl TakShape {
    pub(super) fn center(&self) -> Option<Point> {
        match self {
            Self::Circle(_) | Self::Ellipse { .. } | Self::Rectangle { .. } => None,
            Self::Drawing(points) if !points.is_empty() => {
                let (lat, lon) = points.iter().fold((0.0, 0.0), |(lat, lon), point| {
                    (lat + point.lat, lon + point.lon)
                });
                let count = points.len() as f64;
                Some(Point {
                    lat: lat / count,
                    lon: lon / count,
                })
            }
            Self::Drawing(_) => None,
        }
    }
}

impl TakCotParser {
    pub(super) fn vehicle_model_from_xml(
        event_type: &str,
        xml: &str,
    ) -> Option<VehicleModelIdentity> {
        let model_tag = Self::start_tag(xml, "model")?;
        let model_type = Self::attribute(model_tag, "type").unwrap_or_default();
        if !event_type.eq_ignore_ascii_case("u-d-v-m")
            && !model_type.eq_ignore_ascii_case("vehicle")
        {
            return None;
        }
        let name = Self::attribute(model_tag, "name")?;
        if name.trim().is_empty() {
            return None;
        }
        let category = Self::attribute(model_tag, "category").unwrap_or_default();
        Some(VehicleModelIdentity::from_cot(&category, &name, None))
    }

    pub(super) fn track_course_from_xml(xml: &str) -> Option<f64> {
        Self::start_tag(xml, "track")
            .and_then(|tag| Self::attribute(tag, "course"))
            .and_then(|value| value.parse::<f64>().ok())
            .filter(|course| course.is_finite())
            .map(|course| course.rem_euclid(360.0))
    }

    pub(super) fn shape_from_xml(xml: &str) -> Option<TakShape> {
        let shape = Self::tag_contents(xml, "shape").unwrap_or(xml);
        if let Some(tag) = Self::start_tag(shape, "circle") {
            let radius = Self::attribute(tag, "radius")?.parse::<f64>().ok()?;
            return (radius.is_finite() && radius > 0.0).then_some(TakShape::Circle(radius));
        }
        if let Some(tag) = Self::start_tag(shape, "ellipse") {
            let major = Self::attribute(tag, "major")?.parse::<f64>().ok()?;
            let minor = Self::attribute(tag, "minor")
                .and_then(|value| value.parse::<f64>().ok())
                .unwrap_or(major);
            let rotation_degrees = Self::attribute(tag, "angle")
                .and_then(|value| value.parse::<f64>().ok())
                .unwrap_or(0.0);
            if major.is_finite()
                && major > 0.0
                && minor.is_finite()
                && minor > 0.0
                && rotation_degrees.is_finite()
            {
                return Some(TakShape::Ellipse {
                    width: major * 2.0,
                    height: minor * 2.0,
                    rotation_degrees,
                });
            }
            return None;
        }
        if let Some(tag) = Self::start_tag(shape, "rectangle") {
            let width = Self::attribute(tag, "width")
                .or_else(|| Self::attribute(tag, "width_m"))
                .and_then(|value| value.parse::<f64>().ok());
            let height = Self::attribute(tag, "height")
                .or_else(|| Self::attribute(tag, "height_m"))
                .and_then(|value| value.parse::<f64>().ok());
            if let (Some(width), Some(height)) = (width, height)
                && width.is_finite()
                && height.is_finite()
                && width > 0.0
                && height > 0.0
            {
                return Some(TakShape::Rectangle { width, height });
            }
        }
        let points = Self::repeated_link_points(shape);
        (points.len() >= 2).then_some(TakShape::Drawing(points))
    }

    pub(super) fn repeated_link_points(xml: &str) -> Vec<Point> {
        let mut points = Vec::new();
        let mut offset = 0;
        while let Some(relative) = xml[offset..].find("<link") {
            let start = offset + relative;
            let Some(end) = xml[start..].find('>') else {
                break;
            };
            let tag = &xml[start..start + end + 1];
            if let Some(value) = Self::attribute(tag, "point")
                && let Some(point) = Self::parse_point_pair(&value)
            {
                points.push(point);
            }
            offset = start + end + 1;
        }
        points
    }

    pub(super) fn point_from_tag(xml: &str, name: &str) -> Option<Point> {
        let tag = Self::start_tag(xml, name)?;
        let lat = Self::attribute(tag, "lat")?.parse().ok()?;
        let lon = Self::attribute(tag, "lon")?.parse().ok()?;
        Self::valid_point(lat, lon)
    }

    pub(super) fn parse_point_pair(value: &str) -> Option<Point> {
        let mut values = value.split(',');
        let lat = values.next()?.trim().parse().ok()?;
        let lon = values.next()?.trim().parse().ok()?;
        Self::valid_point(lat, lon)
    }

    pub(super) fn rectangle_dimensions(points: &[Point]) -> (f64, f64) {
        let min_lat = points
            .iter()
            .map(|point| point.lat)
            .fold(f64::INFINITY, f64::min);
        let max_lat = points
            .iter()
            .map(|point| point.lat)
            .fold(f64::NEG_INFINITY, f64::max);
        let min_lon = points
            .iter()
            .map(|point| point.lon)
            .fold(f64::INFINITY, f64::min);
        let max_lon = points
            .iter()
            .map(|point| point.lon)
            .fold(f64::NEG_INFINITY, f64::max);
        let center_lat = (min_lat + max_lat) * 0.5;
        (
            ((max_lon - min_lon).abs() * 111_320.0 * center_lat.to_radians().cos()).max(1.0),
            ((max_lat - min_lat).abs() * 111_320.0).max(1.0),
        )
    }

    pub(super) fn valid_point(lat: f64, lon: f64) -> Option<Point> {
        (lat.is_finite()
            && (-90.0..=90.0).contains(&lat)
            && lon.is_finite()
            && (-180.0..=180.0).contains(&lon))
        .then_some(Point { lat, lon })
    }

    pub(super) fn start_tag<'a>(xml: &'a str, name: &str) -> Option<&'a str> {
        let prefix = format!("<{name}");
        let start = xml.find(&prefix)?;
        let end = xml[start..].find('>')? + start + 1;
        Some(&xml[start..end])
    }

    pub(super) fn tag_contents<'a>(xml: &'a str, name: &str) -> Option<&'a str> {
        let start_tag = format!("<{name}");
        let start = xml.find(&start_tag)?;
        let content_start = xml[start..].find('>')? + start + 1;
        let end = xml[content_start..].find(&format!("</{name}>"))? + content_start;
        Some(&xml[content_start..end])
    }

    pub(super) fn attribute(tag: &str, name: &str) -> Option<String> {
        let mut offset = 0;
        while let Some(relative) = tag[offset..].find(name) {
            let start = offset + relative;
            let boundary = tag[..start].chars().next_back();
            if boundary.is_none_or(|value| value.is_ascii_whitespace()) {
                let value = tag[start + name.len()..].trim_start();
                let value = value.strip_prefix('=')?.trim_start();
                let quote = value.chars().next()?;
                if quote != '"' && quote != '\'' {
                    return None;
                }
                let value = &value[quote.len_utf8()..];
                let end = value.find(quote)?;
                return Some(Self::decode_entities(&value[..end]));
            }
            offset = start + name.len();
        }
        None
    }

    pub(super) fn decode_entities(value: &str) -> String {
        let mut value = value.to_owned();
        for (entity, replacement) in [
            ("&amp;", "&"),
            ("&quot;", "\""),
            ("&apos;", "'"),
            ("&lt;", "<"),
            ("&gt;", ">"),
        ] {
            value = value.replace(entity, replacement);
        }
        value
    }
}
