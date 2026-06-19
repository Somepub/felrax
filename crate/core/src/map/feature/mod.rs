impl Feature {
    pub fn dot(uid: impl Into<String>, lat: f64, lon: f64, size: f32, color: Color32) -> Self {
        Self {
            uid: uid.into(),
            pos: Some(Point { lat, lon }),
            style: Some(Style::dot(size, color)),
            geom: Some(feature::Geom::Dot(Dot {})),
        }
    }

    pub fn rectangle(
        uid: impl Into<String>,
        lat: f64,
        lon: f64,
        width_m: f64,
        height_m: f64,
        style: Style,
    ) -> Self {
        Self {
            uid: uid.into(),
            pos: Some(Point { lat, lon }),
            style: Some(style),
            geom: Some(feature::Geom::Rectangle(Rectangle { width_m, height_m })),
        }
    }

    pub fn circle(uid: impl Into<String>, lat: f64, lon: f64, radius_m: f64, style: Style) -> Self {
        Self {
            uid: uid.into(),
            pos: Some(Point { lat, lon }),
            style: Some(style),
            geom: Some(feature::Geom::Circle(Circle { radius_m })),
        }
    }

    pub fn milsymbol(
        uid: impl Into<String>,
        lat: f64,
        lon: f64,
        sidc: impl Into<String>,
        size: f32,
    ) -> Self {
        Self {
            uid: uid.into(),
            pos: Some(Point { lat, lon }),
            style: Some(Style::symbol(size)),
            geom: Some(feature::Geom::Milsymbol(MilSymbol { sidc: sidc.into() })),
        }
    }
}

impl Style {
    pub fn dot(size: f32, color: Color32) -> Self {
        Self {
            rgba: Some(color.into()),
            stroke: 0.0,
            size,
            fill: false,
            fill_rgba: None,
        }
    }

    pub fn symbol(size: f32) -> Self {
        Self {
            rgba: None,
            stroke: 0.0,
            size,
            fill: false,
            fill_rgba: None,
        }
    }

    pub fn shape(outline: Color, stroke: f32, fill: Option<Color>) -> Self {
        Self {
            rgba: Some(outline.into()),
            stroke,
            size: 0.0,
            fill: fill.is_some(),
            fill_rgba: fill.map(Into::into),
        }
    }
}
