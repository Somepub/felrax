//! Favorite object navigation rail.

use super::{
    AddMapAction, Align2, Area, ButtonContent, ButtonVariant, Color32, ComponentButtons,
    ComponentIcons, ComponentMedia, FXL, FontId, Frame, Id, MAX_FAVORITES, MapWidget,
    MilSymbolDragPayload, Order, R8, R10, R12, Rect, S4, S6, SW, Sense, SidebarEdge, SmartSidebar,
    SmartSidebarItem, SmartSidebarSelection, SmartSidebarSettings, Spinner, Stroke, StrokeKind, Ui,
    UiIcon, UiTheme, paint_sidebar_action_preview, pos2, safe_insets, sidebar_thumb, vec2,
};
use crate::ui::components::ButtonSpec;

struct SidebarHandleState<'a> {
    theme: UiTheme,
    settings: &'a SmartSidebarSettings,
    items: &'a mut Vec<SmartSidebarItem>,
    open_id: Id,
    open: &'a mut bool,
    selection: &'a mut SmartSidebarSelection,
}

struct SidebarRailState<'a> {
    theme: UiTheme,
    settings: &'a SmartSidebarSettings,
    items: &'a mut Vec<SmartSidebarItem>,
    open_id: Id,
    selection: &'a mut SmartSidebarSelection,
    selection_mode: bool,
}

struct SidebarDragState<'a> {
    id: Id,
    delta_x: f32,
    settings: &'a SmartSidebarSettings,
    open_id: Id,
    open: &'a mut bool,
    selection: &'a mut SmartSidebarSelection,
}

impl SmartSidebar {
    pub fn new(id: impl std::hash::Hash + std::fmt::Debug) -> Self {
        Self {
            id: Id::unique(id),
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
        theme: UiTheme,
        settings: &SmartSidebarSettings,
        items: &mut Vec<SmartSidebarItem>,
        selection_mode: bool,
    ) -> SmartSidebarSelection {
        ui.ctx().data_mut(|data| {
            data.insert_temp(Id::unique("smart_sidebar_thumb_budget"), 0usize);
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
            item_removed: false,
            cancelled: false,
        };

        if !selection_mode {
            self.handle_edge_swipe(ui, settings, open_id, &mut open, &mut selection);
            self.show_handle(
                ui,
                SidebarHandleState {
                    theme,
                    settings,
                    items,
                    open_id,
                    open: &mut open,
                    selection: &mut selection,
                },
            );
        }

        if !open {
            return selection;
        }

        self.show_rail(
            ui,
            SidebarRailState {
                theme,
                settings,
                items,
                open_id,
                selection: &mut selection,
                selection_mode,
            },
        );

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
                SidebarDragState {
                    id: self.id.with("edge_swipe_accum"),
                    delta_x: response.drag_delta().x,
                    settings,
                    open_id,
                    open,
                    selection,
                },
            );
        }

        if response.drag_stopped() {
            ui.ctx()
                .data_mut(|data| data.insert_temp(self.id.with("edge_swipe_accum"), 0.0_f32));
        }
    }

    fn show_handle(&self, ui: &mut Ui, state: SidebarHandleState<'_>) {
        let SidebarHandleState {
            theme,
            settings,
            items,
            open_id,
            open,
            selection,
        } = state;
        let edge_inset = self.edge_inset(settings.edge, ui.ctx().pixels_per_point());

        Area::new(self.id.with("handle"))
            .order(Order::Debug)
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

                ui.painter().rect_filled(rect, R10, theme.toolbar_bg);

                ui.painter().rect_stroke(
                    rect,
                    R10,
                    Stroke::new(SW, theme.toolbar_border),
                    StrokeKind::Inside,
                );

                let center = rect.center();
                let dx = 4.0 * settings.edge.direction();
                let chevron_center = center + vec2(0.0, 15.0);

                ComponentIcons::paint(
                    ui,
                    center - vec2(0.0, 20.0),
                    UiIcon::Star,
                    theme.primary,
                    10.0,
                );

                ui.painter().line_segment(
                    [
                        chevron_center + vec2(-dx, -7.0),
                        chevron_center + vec2(dx, 0.0),
                    ],
                    Stroke::new(2.0, theme.text_muted),
                );

                ui.painter().line_segment(
                    [
                        chevron_center + vec2(dx, 0.0),
                        chevron_center + vec2(-dx, 7.0),
                    ],
                    Stroke::new(2.0, theme.text_muted),
                );

                response.clone().on_hover_text("Favorites");

                let accepts_drag = response.contains_pointer()
                    && (eframe::egui::DragAndDrop::has_payload_of_type::<AddMapAction>(ui.ctx())
                        || eframe::egui::DragAndDrop::has_payload_of_type::<MilSymbolDragPayload>(
                            ui.ctx(),
                        ));
                if accepts_drag && !*open {
                    *open = true;
                    ui.ctx().data_mut(|data| data.insert_temp(open_id, true));
                    selection.open_changed = true;
                    ui.ctx().request_repaint();
                }

                if accepts_drag
                    && items.len() < MAX_FAVORITES
                    && ui.input(|input| input.pointer.any_released())
                {
                    if eframe::egui::DragAndDrop::has_payload_of_type::<AddMapAction>(ui.ctx())
                        && let Some(action) =
                            eframe::egui::DragAndDrop::take_payload::<AddMapAction>(ui.ctx())
                    {
                        items.push(SmartSidebarItem::from_action(items.len(), &action));
                        selection.item_added = true;
                    } else if eframe::egui::DragAndDrop::has_payload_of_type::<
                        MilSymbolDragPayload,
                    >(ui.ctx()) && let Some(payload) =
                        eframe::egui::DragAndDrop::take_payload::<MilSymbolDragPayload>(ui.ctx())
                    {
                        items.push(SmartSidebarItem::from_payload(items.len(), &payload));
                        selection.item_added = true;
                    }
                }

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
                        SidebarDragState {
                            id: self.id.with("handle_swipe_accum"),
                            delta_x: response.drag_delta().x,
                            settings,
                            open_id,
                            open,
                            selection,
                        },
                    );
                }

                if response.drag_stopped() {
                    ui.ctx().data_mut(|data| {
                        data.insert_temp(self.id.with("handle_swipe_accum"), 0.0_f32)
                    });
                }
            });
    }

    fn show_rail(&self, ui: &mut Ui, state: SidebarRailState<'_>) {
        let SidebarRailState {
            theme,
            settings,
            items,
            open_id,
            selection,
            selection_mode,
        } = state;
        let edge_inset = self.edge_inset(settings.edge, ui.ctx().pixels_per_point());

        Area::new(self.id.with("rail"))
            .order(Order::Debug)
            .anchor(
                settings.edge.align(),
                [
                    settings.edge.direction() * (settings.rail_inset + edge_inset),
                    sidebar_top_offset(ui.ctx()),
                ],
            )
            .show(ui.ctx(), |ui| {
                let frame_response = Frame::new()
                    .fill(theme.toolbar_bg)
                    .stroke(Stroke::new(SW, theme.toolbar_border))
                    .corner_radius(R12)
                    .inner_margin(10.0)
                    .show(ui, |ui| {
                        ui.set_width(settings.rail_width);
                        ui.vertical_centered(|ui| {
                            ui.small("FAVORITES");
                        });
                        ui.add_space(S4);

                        let (_, button_rect) =
                            ui.allocate_space(vec2(settings.rail_width, 28.0));
                        if ComponentButtons::button(ui, ButtonSpec { rect: button_rect, theme, label: if selection_mode { "Cancel" } else { "Close" }, id: self.id.with("close"), variant: ButtonVariant::Secondary, content: ButtonContent::Text, enabled: true }) {
                            ui.ctx().data_mut(|data| data.insert_temp(open_id, false));
                            selection.clicked = true;
                            selection.open_changed = true;
                            selection.cancelled = selection_mode;
                        }

                        ui.add_space(S6);
                        ui.separator();
                        ui.add_space(S4);

                        self.show_item_grid(ui, theme, settings, items, selection, selection_mode);
                    });

                if !selection_mode
                    && items.len() < MAX_FAVORITES
                    && !selection.item_added
                    && ui.input(|input| {
                        input.pointer.any_released()
                            && input
                                .pointer
                                .latest_pos()
                                .is_some_and(|pos| frame_response.response.rect.contains(pos))
                    })
                {
                    if eframe::egui::DragAndDrop::has_payload_of_type::<AddMapAction>(ui.ctx())
                        && let Some(action) =
                            eframe::egui::DragAndDrop::take_payload::<AddMapAction>(ui.ctx())
                    {
                        items.push(SmartSidebarItem::from_action(items.len(), &action));
                        selection.item_added = true;
                    } else if eframe::egui::DragAndDrop::has_payload_of_type::<
                        MilSymbolDragPayload,
                    >(ui.ctx()) && let Some(payload) =
                        eframe::egui::DragAndDrop::take_payload::<MilSymbolDragPayload>(ui.ctx())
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
        theme: UiTheme,
        settings: &SmartSidebarSettings,
        items: &mut Vec<SmartSidebarItem>,
        selection: &mut SmartSidebarSelection,
        selection_mode: bool,
    ) {
        let gap = settings.gap;
        let columns = settings.columns.max(1);
        let cell_width = settings.rail_width;
        let cell_height = 38.0_f32;

        let min_cells = if selection_mode || items.len() >= MAX_FAVORITES {
            items.len().max(1)
        } else {
            items.len() + 1
        };
        let total_cells = {
            let rows = min_cells.div_ceil(columns).max(2);
            rows * columns
        };

        let mut new_item = None;
        let mut replacement = None;
        let mut remove_index = None;

        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing = vec2(gap, gap);

            for cell_index in 0..total_cells {
                if cell_index < items.len() {
                    let item = &items[cell_index];

                    if selection_mode {
                        let response = self.paint_item_cell(
                            ui,
                            theme,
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
                            theme,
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
                                theme,
                                Some(item),
                                cell_width,
                                cell_height,
                                Sense::click(),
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
                    if response.response.long_touched() || response.response.secondary_clicked() {
                        remove_index = Some(cell_index);
                    }
                } else {
                    let (rect, response) =
                        ui.allocate_exact_size(vec2(cell_width, cell_height), Sense::hover());

                    let hovering = response
                        .dnd_hover_payload::<MilSymbolDragPayload>()
                        .is_some()
                        || response.dnd_hover_payload::<AddMapAction>().is_some();

                    ui.painter().rect_filled(
                        rect,
                        R8,
                        if hovering {
                            theme.sidebar_drop_bg
                        } else {
                            Color32::TRANSPARENT
                        },
                    );

                    let border_color = if hovering {
                        theme.sidebar_drop_border
                    } else {
                        theme.toolbar_border
                    };

                    ui.painter().rect_stroke(
                        rect,
                        R8,
                        Stroke::new(if hovering { 2.0 } else { 1.0 }, border_color),
                        StrokeKind::Inside,
                    );

                    ui.painter().text(
                        rect.center(),
                        Align2::CENTER_CENTER,
                        if selection_mode { "No favorites" } else { "+" },
                        FontId::proportional(FXL),
                        if hovering {
                            theme.text
                        } else {
                            theme.text_muted
                        },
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

        if let Some(item) = new_item
            && items.len() < MAX_FAVORITES
        {
            items.push(item);
            selection.item_added = true;
        }

        if let Some(index) = remove_index {
            items.remove(index);
            selection.item_removed = true;
            selection.item_index = None;
        }
    }

    fn paint_item_cell(
        &self,
        ui: &mut Ui,
        theme: UiTheme,
        item: Option<&SmartSidebarItem>,
        width: f32,
        height: f32,
        sense: Sense,
    ) -> eframe::egui::Response {
        let (rect, response) = ui.allocate_exact_size(vec2(width, height), sense);

        ui.painter().rect_filled(rect, R8, theme.toolbar_hover_bg);

        ui.painter().rect_stroke(
            rect,
            R8,
            Stroke::new(SW, theme.toolbar_border),
            StrokeKind::Inside,
        );

        let Some(item) = item else {
            return response;
        };

        if let Some(sidc) = item.sidc.as_deref() {
            if let Some(texture) = sidebar_thumb(ui, sidc) {
                let inner = rect.shrink(7.0);
                ComponentMedia::paint_texture_contained(
                    ui,
                    texture.id(),
                    texture.size_vec2(),
                    inner,
                    inner.size(),
                );

                return response;
            }

            ui.put(rect.shrink(8.0), Spinner::new());
            return response;
        }

        if let Some(action) = item.action.as_ref() {
            paint_sidebar_action_preview(ui, theme, rect.shrink(5.0), action);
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
            theme.text,
        );
        response
    }

    fn accumulate_drag(&self, ui: &mut Ui, drag: SidebarDragState<'_>) {
        let SidebarDragState {
            id,
            delta_x,
            settings,
            open_id,
            open,
            selection,
        } = drag;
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

    fn edge_inset(&self, edge: SidebarEdge, pixels_per_point: f32) -> f32 {
        let (left, _, _, right) = safe_insets(pixels_per_point);

        match edge {
            SidebarEdge::Left => left,
            SidebarEdge::Right => right + self.right_occlusion,
        }
    }
}

fn sidebar_top_offset(ctx: &eframe::egui::Context) -> f32 {
    let (top, _, _, _) = safe_insets(ctx.pixels_per_point());
    top + MapWidget::Favorites.margins(ctx).top
}
