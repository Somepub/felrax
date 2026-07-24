use crate::ui::components::tokens::*;
use crate::ui::{
    components::{ComponentIcons, ComponentMedia, MilSymbolDragPayload, UiIcon, UiTheme},
    platform_margin::safe_insets,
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

impl SmartSidebar {
    pub fn new(id: impl std::hash::Hash) -> Self {
        Self {
            id: Id::new(id),
            right_occlusion: 0.0,
        }
    }

    pub fn right_occlusion(mut self, right_occlusion: f32) -> Self {
        self.right_occlusion = right_occlusion;
        self
    }

    pub fn show(
        &self,
        ui: &mut Ui,
        settings: &SmartSidebarSettings,
        items: &mut Vec<SmartSidebarItem>,
        selection_mode: bool,
    ) -> SmartSidebarSelection {
        ui.ctx().data_mut(|data| {
            data.insert_temp(Id::new("smart_sidebar_thumb_budget"), 0usize);
        });

        let open_id = self.id.with("open");
        let mut open = ui
            .ctx()
            .data(|data| data.get_temp::<bool>(open_id).unwrap_or(false));
        if selection_mode {
            open = true;
            ui.ctx().data_mut(|data| data.insert_temp(open_id, true));
        }

        let mut selection = SmartSidebarSelection {
            clicked: false,
            item_index: None,
            open_changed: false,
            item_added: false,
            cancelled: false,
        };

        if !selection_mode {
            self.handle_edge_swipe(ui, settings, open_id, &mut open, &mut selection);
            self.show_handle(ui, settings, open_id, &mut open, &mut selection);
        }

        if !open {
            return selection;
        }

        self.show_rail(ui, settings, items, open_id, &mut selection, selection_mode);

        selection
    }

    fn handle_edge_swipe(
        &self,
        ui: &mut Ui,
        settings: &SmartSidebarSettings,
        open_id: Id,
        open: &mut bool,
        selection: &mut SmartSidebarSelection,
    ) {
        let screen = ui.ctx().content_rect();
        let zone_width = settings.swipe_zone_width;

        let rect = match settings.edge {
            SidebarEdge::Right => Rect::from_min_max(
                pos2(screen.right() - zone_width, screen.top()),
                pos2(screen.right(), screen.bottom()),
            ),
            SidebarEdge::Left => Rect::from_min_max(
                pos2(screen.left(), screen.top()),
                pos2(screen.left() + zone_width, screen.bottom()),
            ),
        };

        let response = ui.interact(rect, self.id.with("edge_swipe"), Sense::drag());

        if response.dragged() {
            self.accumulate_drag(
                ui,
                self.id.with("edge_swipe_accum"),
                response.drag_delta().x,
                settings,
                open_id,
                open,
                selection,
            );
        }

        if response.drag_stopped() {
            ui.ctx()
                .data_mut(|data| data.insert_temp(self.id.with("edge_swipe_accum"), 0.0_f32));
        }
    }

    fn show_handle(
        &self,
        ui: &mut Ui,
        settings: &SmartSidebarSettings,
        open_id: Id,
        open: &mut bool,
        selection: &mut SmartSidebarSelection,
    ) {
        let edge_inset = self.edge_inset(settings.edge);

        Area::new(self.id.with("handle"))
            .order(Order::Foreground)
            .anchor(
                settings.edge.align(),
                [
                    settings.edge.direction() * edge_inset,
                    sidebar_top_offset(ui.ctx()),
                ],
            )
            .show(ui.ctx(), |ui| {
                let (rect, response) =
                    ui.allocate_exact_size(settings.handle_size, Sense::click_and_drag());

                ui.painter().rect_filled(
                    rect,
                    10.0,
                    Color32::from_rgba_unmultiplied(80, 80, 80, settings.alpha),
                );

                ui.painter().rect_stroke(
                    rect,
                    10.0,
                    Stroke::new(SW, Color32::from_white_alpha(80)),
                    StrokeKind::Inside,
                );

                let center = rect.center();
                let dx = 4.0 * settings.edge.direction();

                ui.painter().line_segment(
                    [center + vec2(-dx, -10.0), center + vec2(dx, 0.0)],
                    Stroke::new(2.0, Color32::from_white_alpha(160)),
                );

                ui.painter().line_segment(
                    [center + vec2(dx, 0.0), center + vec2(-dx, 10.0)],
                    Stroke::new(2.0, Color32::from_white_alpha(160)),
                );

                if response.clicked() {
                    *open = !*open;
                    ui.ctx().data_mut(|data| data.insert_temp(open_id, *open));
                    selection.clicked = true;
                    selection.open_changed = true;
                    ui.ctx().request_repaint();
                }

                if response.dragged() {
                    self.accumulate_drag(
                        ui,
                        self.id.with("handle_swipe_accum"),
                        response.drag_delta().x,
                        settings,
                        open_id,
                        open,
                        selection,
                    );
                }

                if response.drag_stopped() {
                    ui.ctx().data_mut(|data| {
                        data.insert_temp(self.id.with("handle_swipe_accum"), 0.0_f32)
                    });
                }
            });
    }

    fn show_rail(
        &self,
        ui: &mut Ui,
        settings: &SmartSidebarSettings,
        items: &mut Vec<SmartSidebarItem>,
        open_id: Id,
        selection: &mut SmartSidebarSelection,
        selection_mode: bool,
    ) {
        let edge_inset = self.edge_inset(settings.edge);

        Area::new(self.id.with("rail"))
            .order(Order::Foreground)
            .anchor(
                settings.edge.align(),
                [
                    settings.edge.direction() * (settings.rail_inset + edge_inset),
                    sidebar_top_offset(ui.ctx()),
                ],
            )
            .show(ui.ctx(), |ui| {
                let background = Color32::from_rgba_unmultiplied(25, 25, 28, settings.alpha);
                let stroke = Stroke::new(SW, Color32::from_white_alpha(40));

                let frame_response = Frame::new()
                    .fill(background)
                    .stroke(stroke)
                    .corner_radius(R12)
                    .inner_margin(10.0)
                    .show(ui, |ui| {
                        ui.set_width(settings.rail_width);

                        if ui
                            .add_sized(
                                [settings.rail_width, 24.0],
                                Button::new(if selection_mode { "Cancel" } else { "Close" }),
                            )
                            .clicked()
                        {
                            ui.ctx().data_mut(|data| data.insert_temp(open_id, false));
                            selection.clicked = true;
                            selection.open_changed = true;
                            selection.cancelled = selection_mode;
                        }

                        ui.add_space(S6);
                        ui.separator();
                        ui.add_space(S4);

                        self.show_item_grid(ui, settings, items, selection, selection_mode);
                    });

                if !selection_mode && !selection.item_added {
                    if let Some(action) = frame_response
                        .response
                        .dnd_release_payload::<AddMapAction>()
                    {
                        items.push(SmartSidebarItem::from_action(items.len(), &action));
                        selection.item_added = true;
                    }
                    if let Some(payload) = frame_response
                        .response
                        .dnd_release_payload::<MilSymbolDragPayload>()
                    {
                        items.push(SmartSidebarItem::from_payload(items.len(), &payload));
                        selection.item_added = true;
                    }
                }
            });
    }

    fn show_item_grid(
        &self,
        ui: &mut Ui,
        settings: &SmartSidebarSettings,
        items: &mut Vec<SmartSidebarItem>,
        selection: &mut SmartSidebarSelection,
        selection_mode: bool,
    ) {
        let gap = settings.gap;
        let columns = settings.columns.max(1);
        let cell_width = settings.rail_width;
        let cell_height = 38.0_f32;

        let min_cells = if selection_mode {
            items.len().max(1)
        } else {
            items.len() + 1
        };
        let total_cells = {
            let rows = ((min_cells + columns - 1) / columns).max(2);
            rows * columns
        };

        let mut new_item = None;
        let mut replacement = None;

        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing = vec2(gap, gap);

            for cell_index in 0..total_cells {
                if cell_index < items.len() {
                    let item = &items[cell_index];

                    if selection_mode {
                        let response = self.paint_item_cell(
                            ui,
                            Some(item),
                            cell_width,
                            cell_height,
                            Sense::click(),
                        );
                        if response.clicked() {
                            selection.clicked = true;
                            selection.item_index = Some(cell_index);
                        }
                        continue;
                    }

                    let Some(payload) = item.action() else {
                        self.paint_item_cell(
                            ui,
                            Some(item),
                            cell_width,
                            cell_height,
                            Sense::hover(),
                        );
                        continue;
                    };
                    let response = ui.dnd_drag_source(
                        self.id.with(("grid_item", cell_index)),
                        payload,
                        |ui| {
                            self.paint_item_cell(
                                ui,
                                Some(item),
                                cell_width,
                                cell_height,
                                Sense::hover(),
                            );
                        },
                    );

                    if let Some(action) = response.response.dnd_release_payload::<AddMapAction>() {
                        replacement = Some((
                            cell_index,
                            SmartSidebarItem::from_action(cell_index, &action),
                        ));
                    }
                    if let Some(payload) = response
                        .response
                        .dnd_release_payload::<MilSymbolDragPayload>()
                    {
                        replacement = Some((
                            cell_index,
                            SmartSidebarItem::from_payload(cell_index, &payload),
                        ));
                    }

                    if response.response.clicked() {
                        selection.clicked = true;
                        selection.item_index = Some(cell_index);
                    }
                } else {
                    let (rect, response) =
                        ui.allocate_exact_size(vec2(cell_width, cell_height), Sense::hover());

                    let hovering = response
                        .dnd_hover_payload::<MilSymbolDragPayload>()
                        .is_some()
                        || response.dnd_hover_payload::<AddMapAction>().is_some();

                    let fill_alpha = if hovering { 80 } else { 0 };
                    ui.painter().rect_filled(
                        rect,
                        8.0,
                        Color32::from_rgba_unmultiplied(70, 70, 100, fill_alpha),
                    );

                    let border_color = if hovering {
                        Color32::from_white_alpha(140)
                    } else {
                        Color32::from_white_alpha(35)
                    };

                    ui.painter().rect_stroke(
                        rect,
                        8.0,
                        Stroke::new(if hovering { 2.0 } else { 1.0 }, border_color),
                        StrokeKind::Inside,
                    );

                    ui.painter().text(
                        rect.center(),
                        Align2::CENTER_CENTER,
                        if selection_mode { "No favorites" } else { "+" },
                        FontId::proportional(FXL),
                        Color32::from_white_alpha(if hovering { 180 } else { 45 }),
                    );

                    if !selection_mode && new_item.is_none() {
                        if let Some(action) = response.dnd_release_payload::<AddMapAction>() {
                            new_item = Some(SmartSidebarItem::from_action(items.len(), &action));
                        }
                        if let Some(payload) =
                            response.dnd_release_payload::<MilSymbolDragPayload>()
                        {
                            new_item = Some(SmartSidebarItem::from_payload(items.len(), &payload));
                        }
                    }
                }
            }
        });

        if let Some((index, item)) = replacement {
            items[index] = item;
            selection.item_added = true;
        }

        if let Some(item) = new_item {
            items.push(item);
            selection.item_added = true;
        }
    }

    fn paint_item_cell(
        &self,
        ui: &mut Ui,
        item: Option<&SmartSidebarItem>,
        width: f32,
        height: f32,
        sense: Sense,
    ) -> eframe::egui::Response {
        let (rect, response) = ui.allocate_exact_size(vec2(width, height), sense);

        ui.painter()
            .rect_filled(rect, R8, Color32::from_rgba_unmultiplied(50, 50, 60, 140));

        ui.painter().rect_stroke(
            rect,
            8.0,
            Stroke::new(SW, Color32::from_white_alpha(50)),
            StrokeKind::Inside,
        );

        let Some(item) = item else {
            return response;
        };

        if let Some(sidc) = item.sidc.as_deref() {
            if let Some(texture) = sidebar_thumb(ui, sidc) {
                let inner = rect.shrink(4.0);

                ui.put(
                    inner,
                    Image::new(ImageSource::Texture(load::SizedTexture::new(
                        texture.id(),
                        inner.size(),
                    ))),
                );

                return response;
            }

            ui.put(rect.shrink(8.0), Spinner::new());
            return response;
        }

        if let Some(action) = item.action.as_ref() {
            paint_sidebar_action_preview(ui, rect.shrink(5.0), action);
            return response;
        }

        let text = if item.label.is_empty() {
            item.id.as_str()
        } else {
            item.label.as_str()
        };

        ui.painter().text(
            rect.center(),
            Align2::CENTER_CENTER,
            text,
            FontId::proportional(11.0),
            Color32::from_white_alpha(220),
        );
        response
    }

    fn accumulate_drag(
        &self,
        ui: &mut Ui,
        id: Id,
        delta_x: f32,
        settings: &SmartSidebarSettings,
        open_id: Id,
        open: &mut bool,
        selection: &mut SmartSidebarSelection,
    ) {
        let mut accumulated = ui.ctx().data(|data| data.get_temp(id).unwrap_or(0.0_f32));
        accumulated += delta_x;

        ui.ctx().data_mut(|data| data.insert_temp(id, accumulated));

        if !*open
            && settings
                .edge
                .inward_drag(accumulated, settings.swipe_threshold)
        {
            *open = true;
            self.finish_drag_toggle(ui, id, open_id, true, selection);
        } else if *open
            && settings
                .edge
                .outward_drag(accumulated, settings.swipe_threshold)
        {
            *open = false;
            self.finish_drag_toggle(ui, id, open_id, false, selection);
        }
    }

    fn finish_drag_toggle(
        &self,
        ui: &mut Ui,
        drag_id: Id,
        open_id: Id,
        open: bool,
        selection: &mut SmartSidebarSelection,
    ) {
        ui.ctx().data_mut(|data| {
            data.insert_temp(open_id, open);
            data.insert_temp(drag_id, 0.0_f32);
        });

        selection.clicked = true;
        selection.open_changed = true;

        ui.ctx().request_repaint();
    }

    fn edge_inset(&self, edge: SidebarEdge) -> f32 {
        let (left, _, _, right) = safe_insets();

        match edge {
            SidebarEdge::Left => left,
            SidebarEdge::Right => right + self.right_occlusion,
        }
    }
}

fn sidebar_top_offset(ctx: &eframe::egui::Context) -> f32 {
    let (top, _, _, _) = safe_insets();
    top + MapWidget::SmartSidebar.margins(ctx).top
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

fn action_label(action: &AddMapAction) -> &str {
    match action {
        AddMapAction::AddObject => "Add object",
        AddMapAction::QuickMarker { .. } => "Dot",
        AddMapAction::QuickText { .. } => "Text",
        AddMapAction::QuickMilSymbol | AddMapAction::MilSymbolPreset { .. } => "MilSymbol",
        AddMapAction::DrawingPreset { drawing, .. } => match drawing {
            crate::ui::widgets::AddMapDrawing::Rectangle => "Rectangle",
            crate::ui::widgets::AddMapDrawing::Circle => "Circle",
        },
        AddMapAction::MilGraphicPreset { label, .. } => label,
    }
}

fn paint_sidebar_action_preview(ui: &mut Ui, rect: Rect, action: &AddMapAction) {
    let theme = UiTheme::tactical_dark();
    let color = match action {
        AddMapAction::QuickMarker { rgba }
        | AddMapAction::QuickText { rgba }
        | AddMapAction::DrawingPreset { rgba, .. } => {
            Color32::from_rgba_unmultiplied(rgba[0], rgba[1], rgba[2], rgba[3])
        }
        AddMapAction::MilGraphicPreset { .. } => theme.map.drawing,
        _ => theme.text,
    };
    match action {
        AddMapAction::QuickMarker { .. } => {
            ui.painter().circle_filled(rect.center(), 5.0, color);
        }
        AddMapAction::QuickText { .. } => {
            ui.painter().text(
                rect.center(),
                Align2::CENTER_CENTER,
                "T",
                FontId::proportional(20.0),
                color,
            );
        }
        AddMapAction::DrawingPreset { drawing, fill, .. } => match drawing {
            crate::ui::widgets::AddMapDrawing::Rectangle => {
                if *fill {
                    ui.painter()
                        .rect_filled(rect.shrink(2.0), 1.0, color.gamma_multiply(0.25));
                }
                ui.painter().rect_stroke(
                    rect.shrink(2.0),
                    1.0,
                    Stroke::new(1.5, color),
                    StrokeKind::Inside,
                );
            }
            crate::ui::widgets::AddMapDrawing::Circle => {
                let radius = rect.height().min(rect.width()) * 0.38;
                if *fill {
                    ui.painter()
                        .circle_filled(rect.center(), radius, color.gamma_multiply(0.25));
                }
                ui.painter()
                    .circle_stroke(rect.center(), radius, Stroke::new(1.5, color));
            }
        },
        AddMapAction::MilGraphicPreset { min_points, .. } => {
            if *min_points <= 1 {
                ComponentIcons::paint(ui, rect.center(), UiIcon::Target, color, 20.0);
            } else if *min_points >= 3 {
                ui.painter().rect_stroke(
                    rect.shrink(3.0),
                    1.0,
                    Stroke::new(1.5, color),
                    StrokeKind::Inside,
                );
            } else {
                ui.painter().line_segment(
                    [rect.left_center(), rect.right_center()],
                    Stroke::new(2.0, color),
                );
            }
        }
        AddMapAction::QuickMilSymbol | AddMapAction::MilSymbolPreset { .. } => {
            ComponentIcons::paint(ui, rect.center(), UiIcon::MilSymbolInfantry, color, 21.0);
        }
        AddMapAction::AddObject => {
            ComponentIcons::paint(ui, rect.center(), UiIcon::Plus, color, 20.0);
        }
    }
}

fn sidebar_thumb(ui: &mut Ui, sidc: &str) -> Option<TextureHandle> {
    let cache_id = Id::new(("smart_sidebar_thumb", sidc));
    let budget_id = Id::new("smart_sidebar_thumb_budget");

    if let Some(texture) = ui
        .ctx()
        .data(|data| data.get_temp::<TextureHandle>(cache_id))
    {
        return Some(texture);
    }

    let used = ui
        .ctx()
        .data(|data| data.get_temp::<usize>(budget_id).unwrap_or(0));

    if used >= 4 {
        ui.ctx().request_repaint();
        return None;
    }

    let render_size = 128;

    let options = MilSymbolOptions {
        size: render_size as f64,
        standard: DStandard::App6D,
        ..Default::default()
    };

    let symbol = MilSymbol::with_options(sidc, options);
    let svg = symbol.as_svg();

    let image = rasterize_symbol_rgba(&svg, render_size, render_size, ui.ctx().pixels_per_point())
        .map(|rendered| {
            ComponentMedia::color_image_from_rgba(rendered.width, rendered.height, &rendered.rgba)
        })
        .unwrap_or_else(|| ComponentMedia::transparent_color_image(render_size, render_size));

    let texture = ui.ctx().load_texture(
        format!("smart_sidebar_thumb:{sidc}"),
        image,
        TextureOptions::LINEAR,
    );

    ui.ctx().data_mut(|data| {
        data.insert_temp(cache_id, texture.clone());

        let used = data.get_temp::<usize>(budget_id).unwrap_or(0);
        data.insert_temp(budget_id, used + 1);
    });

    ui.ctx().request_repaint();

    Some(texture)
}
