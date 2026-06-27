use super::types::Affiliation;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColorMode {
    Light,
    Medium,
    Dark,
}

pub struct Palette {
    pub friend: &'static str,
    pub hostile: &'static str,
    pub neutral: &'static str,
    pub unknown: &'static str,
    pub civilian: &'static str,
}

impl Palette {
    pub fn get(&self, a: Affiliation) -> &'static str {
        match a {
            Affiliation::Friend => self.friend,
            Affiliation::Hostile => self.hostile,
            Affiliation::Neutral => self.neutral,
            Affiliation::Unknown => self.unknown,
        }
    }

    pub fn get_civilian(&self, aff: Affiliation, is_civilian: bool) -> &'static str {
        if is_civilian {
            self.civilian
        } else {
            self.get(aff)
        }
    }
}

pub const FILL_LIGHT: Palette = Palette {
    civilian: "rgb(255,161,255)",
    friend: "rgb(128,224,255)",
    hostile: "rgb(255,128,128)",
    neutral: "rgb(170,255,170)",
    unknown: "rgb(255,255,128)",
};

pub const FILL_MEDIUM: Palette = Palette {
    civilian: "rgb(128,0,128)",
    friend: "rgb(0,168,220)",
    hostile: "rgb(255,48,49)",
    neutral: "rgb(0,226,110)",
    unknown: "rgb(255,255,0)",
};

pub const FILL_DARK: Palette = Palette {
    civilian: "rgb(80,0,80)",
    friend: "rgb(0,107,140)",
    hostile: "rgb(200,0,0)",
    neutral: "rgb(0,160,0)",
    unknown: "rgb(225,220,0)",
};

pub const FRAME_COLOR: Palette = Palette {
    civilian: "rgb(255,0,255)",
    friend: "rgb(0,255,255)",
    hostile: "rgb(255,0,0)",
    neutral: "rgb(0,255,0)",
    unknown: "rgb(255,255,0)",
};

pub fn fill_palette(mode: ColorMode) -> &'static Palette {
    match mode {
        ColorMode::Light => &FILL_LIGHT,
        ColorMode::Medium => &FILL_MEDIUM,
        ColorMode::Dark => &FILL_DARK,
    }
}
