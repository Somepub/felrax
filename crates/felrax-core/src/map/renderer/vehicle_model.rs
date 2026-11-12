//! Vehicle symbol selection for the map model.

use std::borrow::Cow;

const ICON_PREFIX: &str = "felrax-vehicle-model:v1/";
const MAX_ASSET_PACK_BYTES: usize = 1_000_000;
const VEHICLE_ART: &[u8] = include_bytes!("../../../assets/vehicle_models/vehicles.svg");
const ESTONIAN_VEHICLE_ART: &str =
    include_str!("../../../assets/vehicle_models/estonian-vehicles.svg");

pub const VEHICLE_MODEL_ASSET_PACK_BYTES: usize = VEHICLE_ART.len() + ESTONIAN_VEHICLE_ART.len();

const _: () = assert!(VEHICLE_MODEL_ASSET_PACK_BYTES <= MAX_ASSET_PACK_BYTES);

const AIRCRAFT: &[&str] = &[
    "A-10", "AH-1", "AH-6", "AH-64", "AS-350", "ATR-42", "AV-8B", "B-52", "B-350", "B-707",
    "B-727", "B-737", "B-747", "B-757", "C-5", "C-17", "C-20", "C-27", "C-32", "C-40", "C-130",
    "C-141", "C-145", "C-146", "C-208", "C-337", "CASA-212", "CASA-235", "CH-46E", "CH-47",
    "CV-22", "DC-10", "DHC-6", "EA-6B", "EMB-314", "EP-3", "F-15", "F-16", "F-18", "F-22", "F-35",
    "F-4E", "F-117", "HC-27J", "HC-144A", "HH-53", "HH-60", "KC-10", "KC-46", "KC-130", "KC-135",
    "L-100", "L-1011", "M-28", "MH-6", "MH-65", "MQ-1", "MQ-9", "OV-10", "P-3", "PC-12", "RQ-21",
    "SH-3D", "UH-1", "UH-60", "VC-25", "VC-32", "VH-3D", "VH-60N",
];

const AUTOMOBILES: &[&str] = &[
    "15 PAX Van",
    "Ambulance",
    "Coach Bus",
    "DAGOR",
    "Fire Truck",
    "HMMWV",
    "M-113",
    "M-1A2",
    "M-939",
    "NTV",
    "R-11",
    "RZR",
    "School Bus",
    "Stryker",
    "Squad Car",
    "Suburban",
    "Truck",
    "Limousine",
    "Mercedes-Benz UNIMOG 435",
    "Mercedes-Benz ACTROS",
    "Mercedes-Benz 1017",
    "Mercedes-Benz Arocs 3945 8x8",
    "Mercedes-Benz Axor 1829A",
    "Mercedes-Benz Atego 1018A",
    "MAN TGA",
    "MAN 4620",
    "Volvo FH16 550 8x4",
    "Volvo FMX",
    "DAF 4440/4442",
    "SISU E13TP",
    "Mercedes-Benz 250 GD",
    "Mercedes-Benz Greenline G280 CDI",
    "GasGas EC 350F",
    "CV9035",
    "Pasi XA-180EST",
    "Pasi XA-188EST",
    "Arma 6x6",
    "NMS 4x4",
];

const MARITIME: &[&str] = &["CCA", "CCH", "CCM", "CRRC", "RIB"];
const OTHER: &[&str] = &["MFB"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum VehicleModelCategory {
    Aircraft,
    Automobile,
    Maritime,
    Other,
}

impl VehicleModelCategory {
    pub const ALL: [Self; 4] = [
        Self::Aircraft,
        Self::Automobile,
        Self::Maritime,
        Self::Other,
    ];

    pub fn from_cot_value(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            "aircraft" | "air" => Self::Aircraft,
            "automobile" | "automobiles" | "ground" => Self::Automobile,
            "maritime" | "marine" | "watercraft" => Self::Maritime,
            _ => Self::Other,
        }
    }

    pub const fn cot_value(self) -> &'static str {
        match self {
            Self::Aircraft => "Aircraft",
            Self::Automobile => "Automobiles",
            Self::Maritime => "Maritime",
            Self::Other => "Other",
        }
    }

    pub const fn display_name(self) -> &'static str {
        match self {
            Self::Aircraft => "Aircraft",
            Self::Automobile => "Automobile",
            Self::Maritime => "Maritime",
            Self::Other => "Other",
        }
    }

    pub const fn models(self) -> &'static [&'static str] {
        match self {
            Self::Aircraft => AIRCRAFT,
            Self::Automobile => AUTOMOBILES,
            Self::Maritime => MARITIME,
            Self::Other => OTHER,
        }
    }

    const fn slug(self) -> &'static str {
        match self {
            Self::Aircraft => "aircraft",
            Self::Automobile => "automobile",
            Self::Maritime => "maritime",
            Self::Other => "other",
        }
    }

    fn from_slug(value: &str) -> Option<Self> {
        match value {
            "aircraft" => Some(Self::Aircraft),
            "automobile" => Some(Self::Automobile),
            "maritime" => Some(Self::Maritime),
            "other" => Some(Self::Other),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct VehicleModelIdentity {
    pub category: VehicleModelCategory,
    pub name: String,
    pub course_degrees: Option<u16>,
}

impl VehicleModelIdentity {
    /// Returns the concise default name shown beside a vehicle marker.
    pub fn map_label(&self) -> &str {
        [
            "Mercedes-Benz ",
            "Volvo ",
            "MAN ",
            "DAF ",
            "SISU ",
            "GasGas ",
        ]
        .into_iter()
        .find_map(|manufacturer| self.name.strip_prefix(manufacturer))
        .unwrap_or(&self.name)
    }

    pub fn from_cot(category: &str, name: &str, course_degrees: Option<f64>) -> Self {
        Self {
            category: VehicleModelCategory::from_cot_value(category),
            name: name.trim().to_owned(),
            course_degrees: course_degrees
                .filter(|course| course.is_finite())
                .map(|course| course.round().rem_euclid(360.0) as u16),
        }
    }

    pub fn catalogued(category: VehicleModelCategory, name: impl Into<String>) -> Self {
        Self {
            category,
            name: name.into(),
            course_degrees: Some(0),
        }
    }

    pub fn icon_identifier(&self) -> String {
        let course = self
            .course_degrees
            .map_or_else(|| "-".to_owned(), |value| value.to_string());
        format!(
            "{ICON_PREFIX}{}/{course}/{}",
            self.category.slug(),
            percent_encode(&self.name),
        )
    }

    pub fn from_icon_identifier(value: &str) -> Option<Self> {
        let value = value.strip_prefix(ICON_PREFIX)?;
        let mut parts = value.splitn(3, '/');
        let category = VehicleModelCategory::from_slug(parts.next()?)?;
        let course_degrees = match parts.next()? {
            "-" => None,
            value => {
                let value = value.parse::<u16>().ok()?;
                Some((value < 360).then_some(value)?)
            }
        };
        let name = percent_decode(parts.next()?)?;
        (!name.is_empty()).then_some(Self {
            category,
            name,
            course_degrees,
        })
    }

    pub fn is_icon_identifier(value: &str) -> bool {
        value.starts_with(ICON_PREFIX)
    }
}

pub fn vehicle_model_svg(
    identity: &VehicleModelIdentity,
    _color: galileo::Color,
) -> Cow<'static, str> {
    let pack = include_str!("../../../assets/vehicle_models/vehicles.svg");
    let category = match identity.category {
        VehicleModelCategory::Aircraft => "aircraft",
        VehicleModelCategory::Automobile => "automobiles",
        VehicleModelCategory::Maritime => "maritime",
        VehicleModelCategory::Other => "other",
    };
    let mut name = String::new();
    for byte in identity.name.bytes() {
        if byte.is_ascii_alphanumeric() {
            name.push(char::from(byte).to_ascii_lowercase());
        } else if !name.is_empty() && !name.ends_with('-') {
            name.push('-');
        }
    }
    while name.ends_with('-') {
        name.pop();
    }
    let opening = format!("<g id=\"{category}-{name}\">");
    let artwork = (if identity.category == VehicleModelCategory::Automobile {
        extract_profile(ESTONIAN_VEHICLE_ART, &opening).or_else(|| extract_profile(pack, &opening))
    } else {
        extract_profile(pack, &opening)
    })
    .or_else(|| match identity.category {
        VehicleModelCategory::Aircraft => extract_profile(pack, "<g id=\"aircraft-a-10\">"),
        VehicleModelCategory::Automobile => extract_profile(pack, "<g id=\"automobiles-hmmwv\">"),
        VehicleModelCategory::Maritime => extract_profile(pack, "<g id=\"maritime-rib\">"),
        VehicleModelCategory::Other => extract_profile(pack, "<g id=\"other-mfb\">"),
    })
    .unwrap_or_default();
    let rotation = identity
        .course_degrees
        .map_or(0, |course| i32::from(course));
    Cow::Owned(format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"256\" height=\"256\" viewBox=\"0 0 256 256\"><g transform=\"rotate({rotation} 128 128)\">{artwork}</g></svg>",
    ))
}

fn extract_profile<'a>(pack: &'a str, opening: &str) -> Option<&'a str> {
    let group_start = pack.find(opening)?;
    let content_start = group_start + opening.len();
    let mut cursor = content_start;
    let mut depth = 1usize;
    while cursor < pack.len() {
        let next_open = pack[cursor..].find("<g ").map(|index| cursor + index);
        let next_close = pack[cursor..].find("</g>").map(|index| cursor + index);
        match (next_open, next_close) {
            (_, None) => return None,
            (Some(open), Some(close)) if open < close => {
                depth += 1;
                cursor = open + 3;
            }
            (_, Some(close)) => {
                depth -= 1;
                if depth == 0 {
                    return Some(&pack[content_start..close]);
                }
                cursor = close + 4;
            }
        }
    }
    None
}

fn percent_encode(value: &str) -> String {
    let mut encoded = String::new();
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            encoded.push(char::from(byte));
        } else {
            encoded.push('%');
            encoded.push_str(&format!("{byte:02X}"));
        }
    }
    encoded
}

fn percent_decode(value: &str) -> Option<String> {
    let bytes = value.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            let high = hex_digit(*bytes.get(index + 1)?)?;
            let low = hex_digit(*bytes.get(index + 2)?)?;
            decoded.push((high << 4) | low);
            index += 3;
        } else {
            decoded.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8(decoded).ok()
}

fn hex_digit(value: u8) -> Option<u8> {
    match value {
        b'0'..=b'9' => Some(value - b'0'),
        b'a'..=b'f' => Some(value - b'a' + 10),
        b'A'..=b'F' => Some(value - b'A' + 10),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::{
        MAX_ASSET_PACK_BYTES, VEHICLE_MODEL_ASSET_PACK_BYTES, VehicleModelCategory,
        VehicleModelIdentity, vehicle_model_svg,
    };

    #[test]
    fn complete_vehicle_catalog_has_embedded_raster_art() {
        let mut rendered = 0;
        for category in VehicleModelCategory::ALL {
            for name in category.models() {
                let model = VehicleModelIdentity::catalogued(category, *name);
                let svg = vehicle_model_svg(&model, galileo::Color::rgba(0, 0, 0, 255));
                assert!(
                    svg.contains("data:image/webp;base64,"),
                    "{category:?} {name} did not resolve its embedded artwork"
                );
                let raster = crate::map::rasterize_symbol_rgba(&svg, 48, 48, 1.0)
                    .unwrap_or_else(|| panic!("{category:?} {name} did not rasterize"));
                assert!(
                    raster.rgba.chunks_exact(4).any(|pixel| pixel[3] > 0),
                    "{category:?} {name} rendered transparent"
                );
                rendered += 1;
            }
        }
        assert_eq!(rendered, 113);
        assert!(VEHICLE_MODEL_ASSET_PACK_BYTES <= MAX_ASSET_PACK_BYTES);
    }

    #[test]
    fn vehicle_map_label_omits_manufacturer_prefix() {
        let model = VehicleModelIdentity::catalogued(
            VehicleModelCategory::Automobile,
            "Mercedes-Benz ACTROS",
        );
        assert_eq!(model.map_label(), "ACTROS");

        let model = VehicleModelIdentity::catalogued(VehicleModelCategory::Automobile, "MAN TGA");
        assert_eq!(model.map_label(), "TGA");

        let model = VehicleModelIdentity::catalogued(VehicleModelCategory::Automobile, "CV9035");
        assert_eq!(model.map_label(), "CV9035");
    }
}
