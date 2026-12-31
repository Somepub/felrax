//! Add map radial handling for reusable UI widgets.

use super::radial_menu::{MapRadialMenu, MapRadialMode, RadialAction, RadialItem, RadialMenuStyle};
use crate::ui::components::UiIcon;
use eframe::egui::{Id, Pos2, Rect, Ui};
use felrax_core::{map::MapSymbolSize, profile::CoordinateFormat};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AddMapDrawing {
    Rectangle,
    Circle,
    Ellipse,
    Shape,
    Freehand,
    Line,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum AddMapAction {
    AddObject,
    QuickMarker {
        rgba: [u8; 4],
    },
    QuickText {
        rgba: [u8; 4],
        #[serde(default)]
        value: String,
        #[serde(default)]
        size: u32,
    },
    QuickMilSymbol,
    PhosphorIconPreset {
        name: String,
        #[serde(default)]
        label: String,
        #[serde(default)]
        label_rgba: Option<[u8; 4]>,
        #[serde(default)]
        label_size: u32,
        #[serde(default = "default_phosphor_icon_size_points")]
        size_points: u32,
        rgba: [u8; 4],
    },
    ImagePreset,
    DrawingPreset {
        drawing: AddMapDrawing,
        rgba: [u8; 4],
        fill: bool,
        stroke_width: f32,
    },
    #[cfg(feature = "milgraphics")]
    MilGraphicPreset {
        sidc: String,
        label: String,
        min_points: usize,
    },
    MilSymbolPreset {
        sidc: String,
        label: String,
        #[serde(default)]
        outline: Option<bool>,
        text_fields: std::collections::HashMap<String, String>,
    },
}

fn default_phosphor_icon_size_points() -> u32 {
    MapSymbolSize::FeaturePhosphorIcon.points() as u32
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AddObjectRadialChoice {
    AddItems,
    Task,
    SidebarShortcut,
}

#[derive(Debug, Default)]
pub struct AddObjectRadialResponse {
    pub choice: Option<AddObjectRadialChoice>,
    pub close: bool,
}

pub struct AddObjectRadialMenu {
    id: Id,
    map_rect: Rect,
    center: Pos2,
    latitude: f64,
    longitude: f64,
    favorites_enabled: bool,
    coordinate_format: CoordinateFormat,
}

impl AddObjectRadialMenu {
    pub fn new(
        id: impl std::hash::Hash + std::fmt::Debug,
        map_rect: Rect,
        center: Pos2,
        latitude: f64,
        longitude: f64,
        favorites_enabled: bool,
        coordinate_format: CoordinateFormat,
    ) -> Self {
        Self {
            id: Id::unique(id),
            map_rect,
            center,
            latitude,
            longitude,
            favorites_enabled,
            coordinate_format,
        }
    }

    pub fn show(self, ui: &mut Ui) -> AddObjectRadialResponse {
        let mut items = [
            RadialItem::Action {
                icon: UiIcon::Plus,
                action: RadialAction::AddItems,
                enabled: true,
            },
            RadialItem::Action {
                icon: UiIcon::Check,
                action: RadialAction::Task,
                enabled: true,
            },
            RadialItem::Empty,
            if self.favorites_enabled {
                RadialItem::Action {
                    icon: UiIcon::Star,
                    action: RadialAction::SidebarShortcut,
                    enabled: true,
                }
            } else {
                RadialItem::Empty
            },
            RadialItem::Empty,
            RadialItem::Empty,
        ];

        let radius = RadialMenuStyle::default().outer_radius;
        let rotation = inward_rotation(self.center, self.map_rect, radius);
        if rotation.is_some() {
            items.swap(1, 3);
        }
        let result = MapRadialMenu::new(
            self.id,
            MapRadialMode::AddObject,
            self.map_rect,
            self.center,
            &items,
            Some((self.latitude, self.longitude)),
            self.coordinate_format,
        )
        .rotated(rotation.unwrap_or_default())
        .show(ui);

        AddObjectRadialResponse {
            choice: match result.clicked_action {
                Some(RadialAction::AddItems) => Some(AddObjectRadialChoice::AddItems),
                Some(RadialAction::Task) => Some(AddObjectRadialChoice::Task),
                Some(RadialAction::SidebarShortcut) => Some(AddObjectRadialChoice::SidebarShortcut),
                _ => None,
            },
            close: result.close,
        }
    }
}

// Place two adjacent sectors either side of the inward direction. The map
// anchor stays fixed even when part of the ring extends beyond the viewport.
pub(super) fn inward_rotation(center: Pos2, rect: Rect, radius: f32) -> Option<f32> {
    let inward = |value: f32, min: f32, max: f32| -> f32 {
        if (value - min).min(max - value) >= radius {
            0.0
        } else if value < (min + max) * 0.5 {
            1.0
        } else {
            -1.0
        }
    };
    let x = inward(center.x, rect.left(), rect.right());
    let y = inward(center.y, rect.top(), rect.bottom());
    (x != 0.0 || y != 0.0).then(|| y.atan2(x) + std::f32::consts::FRAC_PI_3)
}
