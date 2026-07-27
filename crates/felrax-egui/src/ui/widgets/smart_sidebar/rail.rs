use super::*;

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
