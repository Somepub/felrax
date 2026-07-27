use crate::ui::components::tokens::*;

mod preview;
mod rail;

use crate::ui::{
    components::{ComponentIcons, ComponentMedia, MilSymbolDragPayload, UiIcon, UiTheme},
    platform::margin::safe_insets,
    widget_margin::MapWidget,
    widgets::AddMapAction,
};
use eframe::egui::{
    Align2, Area, Button, Color32, FontId, Frame, Id, Image, ImageSource, Order, Rect, Sense,
    Spinner, Stroke, StrokeKind, TextureHandle, TextureOptions, Ui, Vec2, load, pos2, vec2,
};
use felrax_core::{
    map::{MarkerMode, MarkerStateHandle, rasterize_symbol_rgba},
    milsymbol::{DStandard, MilSymbol, MilSymbolOptions, MilSymbolTextState},
};
use preview::*;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SidebarEdge {
    Left,
    Right,
}

impl Default for SidebarEdge {
    fn default() -> Self {
        Self::Right
    }
}

impl SidebarEdge {
    fn align(self) -> Align2 {
        match self {
            Self::Left => Align2::LEFT_TOP,
            Self::Right => Align2::RIGHT_TOP,
        }
    }

    fn direction(self) -> f32 {
        match self {
            Self::Left => 1.0,
            Self::Right => -1.0,
        }
    }

    fn inward_drag(self, value: f32, threshold: f32) -> bool {
        match self {
            Self::Left => value > threshold,
            Self::Right => value < -threshold,
        }
    }

    fn outward_drag(self, value: f32, threshold: f32) -> bool {
        match self {
            Self::Left => value < -threshold,
            Self::Right => value > threshold,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SmartSidebarSettings {
    pub edge: SidebarEdge,
    pub handle_size: Vec2,
    pub icon_size: f32,
    pub columns: usize,
    pub alpha: u8,
    pub gap: f32,
    pub rail_width: f32,
    pub rail_inset: f32,
    pub swipe_zone_width: f32,
    pub swipe_threshold: f32,
}

impl Default for SmartSidebarSettings {
    fn default() -> Self {
        Self {
            edge: SidebarEdge::Right,
            handle_size: vec2(18.0, 88.0),
            icon_size: 72.0,
            columns: 1,
            alpha: 210,
            gap: 6.0,
            rail_width: 64.0,
            rail_inset: 18.0,
            swipe_zone_width: 24.0,
            swipe_threshold: 40.0,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SmartSidebarItem {
    pub id: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub sidc: Option<String>,
    #[serde(default)]
    pub text_fields: std::collections::HashMap<String, String>,
    #[serde(default)]
    pub standard: u32,
    #[serde(default)]
    pub action: Option<AddMapAction>,
}

impl SmartSidebarItem {
    fn from_payload(index: usize, payload: &MilSymbolDragPayload) -> Self {
        Self {
            id: format!("ms_{index}"),
            label: payload.label.clone(),
            sidc: if payload.sidc.is_empty() {
                None
            } else {
                Some(payload.sidc.clone())
            },
            text_fields: payload.text_fields.clone(),
            standard: payload.standard,
            action: Some(AddMapAction::MilSymbolPreset {
                sidc: payload.sidc.clone(),
                label: payload.label.clone(),
                text_fields: payload.text_fields.clone(),
                standard: payload.standard,
            }),
        }
    }

    fn from_action(index: usize, action: &AddMapAction) -> Self {
        let (label, sidc, text_fields, standard) = match action {
            AddMapAction::MilSymbolPreset {
                sidc,
                label,
                text_fields,
                standard,
            } => (
                label.clone(),
                Some(sidc.clone()),
                text_fields.clone(),
                *standard,
            ),
            _ => (action_label(action).to_owned(), None, Default::default(), 0),
        };
        Self {
            id: format!("feature_{index}"),
            label,
            sidc,
            text_fields,
            standard,
            action: Some(action.clone()),
        }
    }

    fn action(&self) -> Option<AddMapAction> {
        self.action.clone().or_else(|| {
            self.sidc.clone().map(|sidc| AddMapAction::MilSymbolPreset {
                sidc,
                label: self.label.clone(),
                text_fields: self.text_fields.clone(),
                standard: self.standard,
            })
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SmartSidebarSelection {
    pub clicked: bool,
    pub item_index: Option<usize>,
    pub open_changed: bool,
    pub item_added: bool,
    pub cancelled: bool,
}

pub struct SmartSidebar {
    id: Id,
    right_occlusion: f32,
}

#[derive(Default)]
pub struct SmartSidebarWidget {
    items: Vec<SmartSidebarItem>,
    settings: SmartSidebarSettings,
    loaded: bool,
}

pub enum SmartSidebarWidgetResult {
    Selected(AddMapAction),
    MapDrop {
        action: AddMapAction,
        screen_position: galileo_types::cartesian::Point2,
    },
    Cancelled,
}

impl SmartSidebarWidget {
    fn load_persisted_state(&mut self, ui: &Ui) {
        if self.loaded {
            return;
        }

        self.items = ui.ctx().data_mut(|data| {
            data.get_persisted(Id::new("smart_sidebar_items"))
                .unwrap_or_default()
        });
        self.settings = ui.ctx().data_mut(|data| {
            data.get_persisted(Id::new("smart_sidebar_settings"))
                .unwrap_or_default()
        });
        self.loaded = true;
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        marker_meta: &MarkerStateHandle,
        panel_open: bool,
        selection_mode: bool,
    ) -> Option<SmartSidebarWidgetResult> {
        self.load_persisted_state(ui);
        let margins = MapWidget::SmartSidebar.margins(ui.ctx());

        let right_occlusion = if panel_open {
            let content = ui.ctx().content_rect();
            if content.height() > content.width() {
                0.0
            } else {
                #[cfg(any(target_os = "android", feature = "android-preview"))]
                {
                    content.width() * crate::ui::components::DEFAULT_LANDSCAPE_WIDTH_FRACTION
                        + margins.landscape_panel_gap
                }
                #[cfg(not(any(target_os = "android", feature = "android-preview")))]
                {
                    crate::ui::components::DEFAULT_PANEL_W + margins.landscape_panel_gap
                }
            }
        } else {
            0.0
        };

        let selection = SmartSidebar::new("smart_sidebar_main")
            .right_occlusion(right_occlusion)
            .show(ui, &self.settings, &mut self.items, selection_mode);

        let mut result = selection
            .cancelled
            .then_some(SmartSidebarWidgetResult::Cancelled);
        if let Some(index) = selection.item_index {
            if let Some(item) = self.items.get(index) {
                if let Some(action) = item.action() {
                    if selection_mode {
                        ui.ctx().data_mut(|data| {
                            data.insert_temp(Id::new("smart_sidebar_main").with("open"), false)
                        });
                        result = Some(SmartSidebarWidgetResult::Selected(action));
                    } else if let AddMapAction::MilSymbolPreset {
                        sidc,
                        text_fields,
                        standard,
                        ..
                    } = action
                    {
                        let mut meta = marker_meta.write();
                        let mut builder = meta.milsymbol_builder.clone().unwrap_or_default();

                        meta.mode = MarkerMode::MilSymbol;
                        meta.sidc = Some(sidc);
                        builder.standard = DStandard::from_wire_value(standard);
                        builder.text = MilSymbolTextState::from_map(&text_fields);
                        meta.milsymbol_builder = Some(builder);
                    }
                }
            }
        }

        if !selection_mode && let Some((action, screen_position)) = Self::accept_map_drop(ui) {
            result = Some(SmartSidebarWidgetResult::MapDrop {
                action,
                screen_position,
            });
        }

        if selection.item_added {
            ui.ctx().data_mut(|data| {
                data.insert_persisted(Id::new("smart_sidebar_items"), self.items.clone());
            });
        }

        result
    }

    fn accept_map_drop(ui: &mut Ui) -> Option<(AddMapAction, galileo_types::cartesian::Point2)> {
        let map_rect = ui.max_rect();
        let response = ui.interact(map_rect, Id::new("smart_sidebar_map_drop"), Sense::hover());

        let action = if let Some(action) = response.dnd_release_payload::<AddMapAction>() {
            (*action).clone()
        } else if let Some(payload) = response.dnd_release_payload::<MilSymbolDragPayload>() {
            AddMapAction::MilSymbolPreset {
                sidc: payload.sidc.clone(),
                label: payload.label.clone(),
                text_fields: payload.text_fields.clone(),
                standard: payload.standard,
            }
        } else {
            return None;
        };

        let Some(pointer_pos) = ui.input(|input| input.pointer.interact_pos()) else {
            return None;
        };

        let screen_point = galileo_types::cartesian::Point2::new(
            (pointer_pos.x - map_rect.left()) as f64,
            (pointer_pos.y - map_rect.top()) as f64,
        );

        Some((action, screen_point))
    }
}
