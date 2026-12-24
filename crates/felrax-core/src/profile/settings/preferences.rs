use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum MapTilePreference {
    Online(String),
    Local(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum LocalTileFormat {
    Mbtiles,
    Pmtiles,
    Directory,
}

impl LocalTileFormat {
    pub const ALL: [Self; 2] = [Self::Mbtiles, Self::Pmtiles];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Mbtiles => "MBTiles",
            Self::Pmtiles => "PMTiles",
            Self::Directory => "XYZ Directory",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocalTileSource {
    pub id: String,
    pub name: String,
    pub path: String,
    pub format: LocalTileFormat,
    pub size_mb: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
pub enum ScreenOrientation {
    #[default]
    Auto,
    Landscape,
    Portrait,
}

impl ScreenOrientation {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::Landscape => "Landscape",
            Self::Portrait => "Portrait",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum ManualIntervalUnit {
    #[default]
    Seconds,
    Minutes,
}

impl ManualIntervalUnit {
    pub const ALL: &'static [Self] = &[Self::Seconds, Self::Minutes];

    pub fn label(self) -> &'static str {
        match self {
            Self::Seconds => "Seconds",
            Self::Minutes => "Minutes",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum CoordinateFormat {
    #[default]
    DecimalDegrees,
    DegreesMinutes,
    Mgrs,
    Utm,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum TileCacheLimit {
    #[default]
    Unlimited,
    Mb256,
    Mb500,
    Gb1,
}

impl TileCacheLimit {
    pub const ALL: &'static [Self] = &[Self::Unlimited, Self::Mb256, Self::Mb500, Self::Gb1];

    pub fn label(self) -> &'static str {
        match self {
            Self::Mb256 => "256 MB",
            Self::Mb500 => "500 MB",
            Self::Gb1 => "1 GB",
            Self::Unlimited => "Unlimited",
        }
    }

    pub fn bytes(self) -> Option<u64> {
        match self {
            Self::Mb256 => Some(256 * 1024 * 1024),
            Self::Mb500 => Some(500 * 1024 * 1024),
            Self::Gb1 => Some(1024 * 1024 * 1024),
            Self::Unlimited => None,
        }
    }
}

impl CoordinateFormat {
    pub const ALL: &'static [CoordinateFormat] = &[
        CoordinateFormat::DecimalDegrees,
        CoordinateFormat::DegreesMinutes,
        CoordinateFormat::Mgrs,
        CoordinateFormat::Utm,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::DecimalDegrees => "Latitude / longitude",
            Self::DegreesMinutes => "Degrees / minutes",
            Self::Mgrs => "MGRS",
            Self::Utm => "UTM",
        }
    }
}
