use eframe::egui::{
    Align2, Area, Button, Color32, ColorImage, FontId, Frame, Id, Image, ImageSource, Order, Rect,
    Sense, Spinner, Stroke, StrokeKind, TextureHandle, TextureOptions, Ui, Vec2, load, pos2, vec2,
};
use felrax_core::milsymbol::{DStandard, MilSymbol, MilSymbolOptions};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone)]
pub struct MilSymbolDragPayload {
    pub sidc: String,
    pub label: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SidebarEdge {
    Left,
    Right,
}

impl Default for SidebarEdge {
    fn default() -> Self {
        SidebarEdge::Left
    }
}

impl SidebarEdge {
    fn align2(self) -> Align2 {
        match self {
            SidebarEdge::Left => Align2::LEFT_CENTER,
            SidebarEdge::Right => Align2::RIGHT_CENTER,
        }
    }

    fn x_dir(self) -> f32 {
        match self {
            SidebarEdge::Left => 1.0,
            SidebarEdge::Right => -1.0,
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
    pub handle_inset: f32,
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
            columns: 3,
            alpha: 200,
            gap: 6.0,
            handle_inset: 10.0,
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
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SmartSidebarSelection {
    pub clicked: bool,
    pub item_index: Option<usize>,
    pub open_changed: bool,
    pub item_added: bool,
}

pub struct SmartSidebar {
    pub id: Id,
}

impl SmartSidebar {
    pub fn new(id_salt: impl std::hash::Hash) -> Self {
        Self {
            id: Id::new(id_salt),
        }
    }

    pub fn show(
        &self,
        ui: &mut Ui,
        settings: &mut SmartSidebarSettings,
        items: &mut Vec<SmartSidebarItem>,
    ) -> SmartSidebarSelection {
        let (_, _, left_inset, right_inset) = super::safe_insets();

        ui.ctx().data_mut(|d| {
            d.insert_temp(Id::new("ms_sidebar_thumb_budget"), 0usize);
        });

        let open_id = self.id.with("open");
        let mut open = ui
            .ctx()
            .data(|d| d.get_temp::<bool>(open_id).unwrap_or(false));

        let mut selection = SmartSidebarSelection {
            clicked: false,
            item_index: None,
            open_changed: false,
            item_added: false,
        };

        let swipe_id = self.id.with("edge_swipe");
        let screen = ui.ctx().content_rect();
        let zone_w = settings.swipe_zone_width;
        let swipe_rect = match settings.edge {
            SidebarEdge::Right => Rect::from_min_max(
                pos2(screen.right() - zone_w, screen.top()),
                pos2(screen.right(), screen.bottom()),
            ),
            SidebarEdge::Left => Rect::from_min_max(
                pos2(screen.left(), screen.top()),
                pos2(screen.left() + zone_w, screen.bottom()),
            ),
        };

        let swipe_resp = ui.interact(swipe_rect, swipe_id, Sense::drag());
        if swipe_resp.dragged() {
            let delta_x = swipe_resp.drag_delta().x;
            let acc_id = self.id.with("swipe_accum");
            let mut acc: f32 = ui.ctx().data(|d| d.get_temp(acc_id).unwrap_or(0.0));
            acc += delta_x;
            ui.ctx().data_mut(|d| d.insert_temp(acc_id, acc));

            let inward = match settings.edge {
                SidebarEdge::Right => acc < -settings.swipe_threshold,
                SidebarEdge::Left => acc > settings.swipe_threshold,
            };
            let outward = match settings.edge {
                SidebarEdge::Right => acc > settings.swipe_threshold,
                SidebarEdge::Left => acc < -settings.swipe_threshold,
            };

            if !open && inward {
                open = true;
                ui.ctx().data_mut(|d| d.insert_temp(open_id, true));
                ui.ctx().data_mut(|d| d.insert_temp(acc_id, 0.0_f32));
                selection.clicked = true;
                selection.open_changed = true;
                ui.ctx().request_repaint();
            } else if open && outward {
                open = false;
                ui.ctx().data_mut(|d| d.insert_temp(open_id, false));
                ui.ctx().data_mut(|d| d.insert_temp(acc_id, 0.0_f32));
                selection.clicked = true;
                selection.open_changed = true;
                ui.ctx().request_repaint();
            }
        }
        if swipe_resp.drag_stopped() {
            let acc_id = self.id.with("swipe_accum");
            ui.ctx().data_mut(|d| d.insert_temp(acc_id, 0.0_f32));
        }

        let edge_inset = match settings.edge {
            SidebarEdge::Right => right_inset,
            SidebarEdge::Left => left_inset,
        };

        Area::new(self.id.with("handle"))
            .order(Order::Foreground)
            .anchor(
                settings.edge.align2(),
                [settings.edge.x_dir() * edge_inset, 0.0],
            )
            .show(ui.ctx(), |ui| {
                let (rect, resp) =
                    ui.allocate_exact_size(settings.handle_size, Sense::click_and_drag());

                let fill = Color32::from_rgba_unmultiplied(80, 80, 80, settings.alpha);
                let stroke = Stroke::new(1.0, Color32::from_white_alpha(80));
                ui.painter().rect_filled(rect, 10.0, fill);
                ui.painter()
                    .rect_stroke(rect, 10.0, stroke, StrokeKind::Inside);

                let mid = rect.center();
                let dx = 4.0 * settings.edge.x_dir();
                ui.painter().line_segment(
                    [mid + vec2(-dx, -10.0), mid + vec2(dx, 0.0)],
                    Stroke::new(2.0, Color32::from_white_alpha(160)),
                );
                ui.painter().line_segment(
                    [mid + vec2(dx, 0.0), mid + vec2(-dx, 10.0)],
                    Stroke::new(2.0, Color32::from_white_alpha(160)),
                );

                if resp.clicked() {
                    open = !open;
                    ui.ctx().data_mut(|d| d.insert_temp(open_id, open));
                    selection.clicked = true;
                    selection.open_changed = true;
                    ui.ctx().request_repaint();
                }

                if resp.dragged() {
                    let delta_x = resp.drag_delta().x;
                    let acc_id = self.id.with("handle_swipe_accum");
                    let mut acc: f32 = ui.ctx().data(|d| d.get_temp(acc_id).unwrap_or(0.0));
                    acc += delta_x;
                    ui.ctx().data_mut(|d| d.insert_temp(acc_id, acc));

                    let inward = match settings.edge {
                        SidebarEdge::Right => acc < -settings.swipe_threshold,
                        SidebarEdge::Left => acc > settings.swipe_threshold,
                    };
                    let outward = match settings.edge {
                        SidebarEdge::Right => acc > settings.swipe_threshold,
                        SidebarEdge::Left => acc < -settings.swipe_threshold,
                    };

                    if !open && inward {
                        open = true;
                        ui.ctx().data_mut(|d| d.insert_temp(open_id, true));
                        ui.ctx().data_mut(|d| d.insert_temp(acc_id, 0.0_f32));
                        selection.clicked = true;
                        selection.open_changed = true;
                        ui.ctx().request_repaint();
                    } else if open && outward {
                        open = false;
                        ui.ctx().data_mut(|d| d.insert_temp(open_id, false));
                        ui.ctx().data_mut(|d| d.insert_temp(acc_id, 0.0_f32));
                        selection.clicked = true;
                        selection.open_changed = true;
                        ui.ctx().request_repaint();
                    }
                }
                if resp.drag_stopped() {
                    let acc_id = self.id.with("handle_swipe_accum");
                    ui.ctx().data_mut(|d| d.insert_temp(acc_id, 0.0_f32));
                }
            });

        if !open {
            return selection;
        }

        Area::new(self.id.with("rail"))
            .order(Order::Foreground)
            .anchor(
                settings.edge.align2(),
                [
                    settings.edge.x_dir() * (settings.rail_inset + edge_inset),
                    0.0,
                ],
            )
            .show(ui.ctx(), |ui| {
                let bg = Color32::from_rgba_unmultiplied(25, 25, 28, settings.alpha);
                let stroke = Stroke::new(1.0, Color32::from_white_alpha(40));

                let frame_resp = Frame::NONE
                    .fill(bg)
                    .stroke(stroke)
                    .corner_radius(12.0)
                    .inner_margin(10.0)
                    .show(ui, |ui| {
                        let rail_width = 40.0;
                        ui.set_width(rail_width);

                        let w = ui.available_width();
                        if ui.add_sized([w, 24.0], Button::new("Close")).clicked() {
                            ui.ctx().data_mut(|d| d.insert_temp(open_id, false));
                            selection.clicked = true;
                            selection.open_changed = true;
                        }

                        ui.add_space(6.0);
                        ui.separator();
                        ui.add_space(4.0);

                        let gap = settings.gap;
                        let cols = settings.columns.max(1);
                        let cell_w = rail_width;
                        let cell_h = 30.0_f32;

                        let min_cells = items.len() + 1;
                        let total_cells = {
                            let rows = ((min_cells + cols - 1) / cols).max(2);
                            rows * cols
                        };

                        let mut new_item: Option<SmartSidebarItem> = None;
                        let mut replace_item: Option<(usize, SmartSidebarItem)> = None;

                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing = vec2(gap, gap);

                            for cell_idx in 0..total_cells {
                                if cell_idx < items.len() {
                                    let item = &items[cell_idx];
                                    let payload = MilSymbolDragPayload {
                                        sidc: item.sidc.clone().unwrap_or_default(),
                                        label: item.label.clone(),
                                    };

                                    let resp = ui.dnd_drag_source(
                                        self.id.with(("grid_item", cell_idx)),
                                        payload,
                                        |ui| {
                                            self.paint_item_cell(ui, Some(item), cell_w, cell_h);
                                        },
                                    );

                                    if let Some(dropped) =
                                        resp.response.dnd_release_payload::<MilSymbolDragPayload>()
                                    {
                                        replace_item = Some((
                                            cell_idx,
                                            SmartSidebarItem {
                                                id: format!("ms_{}", cell_idx),
                                                label: dropped.label.clone(),
                                                sidc: if dropped.sidc.is_empty() {
                                                    None
                                                } else {
                                                    Some(dropped.sidc.clone())
                                                },
                                            },
                                        ));
                                    }

                                    if resp.response.clicked() {
                                        selection.clicked = true;
                                        selection.item_index = Some(cell_idx);
                                    }
                                } else {
                                    let (rect, resp) = ui
                                        .allocate_exact_size(vec2(cell_w, cell_h), Sense::hover());

                                    let hovering =
                                        resp.dnd_hover_payload::<MilSymbolDragPayload>().is_some();

                                    if hovering {
                                        ui.painter().rect_filled(
                                            rect,
                                            8.0,
                                            Color32::from_rgba_unmultiplied(70, 70, 100, 80),
                                        );
                                    }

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
                                        "+",
                                        FontId::proportional(18.0),
                                        Color32::from_white_alpha(if hovering { 180 } else { 45 }),
                                    );

                                    if new_item.is_none() {
                                        if let Some(payload) =
                                            resp.dnd_release_payload::<MilSymbolDragPayload>()
                                        {
                                            new_item = Some(SmartSidebarItem {
                                                id: format!("ms_{}", items.len()),
                                                label: payload.label.clone(),
                                                sidc: if payload.sidc.is_empty() {
                                                    None
                                                } else {
                                                    Some(payload.sidc.clone())
                                                },
                                            });
                                        }
                                    }
                                }
                            }
                        });

                        if let Some((idx, item)) = replace_item {
                            items[idx] = item;
                            selection.item_added = true;
                        }

                        if let Some(item) = new_item {
                            items.push(item);
                            selection.item_added = true;
                        }
                    });

                if !selection.item_added {
                    if let Some(payload) = frame_resp
                        .response
                        .dnd_release_payload::<MilSymbolDragPayload>()
                    {
                        items.push(SmartSidebarItem {
                            id: format!("ms_{}", items.len()),
                            label: payload.label.clone(),
                            sidc: if payload.sidc.is_empty() {
                                None
                            } else {
                                Some(payload.sidc.clone())
                            },
                        });
                        selection.item_added = true;
                    }
                }
            });

        selection
    }

    fn paint_item_cell(&self, ui: &mut Ui, item: Option<&SmartSidebarItem>, w: f32, h: f32) {
        let (rect, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());

        ui.painter()
            .rect_filled(rect, 8.0, Color32::from_rgba_unmultiplied(50, 50, 60, 140));

        ui.painter().rect_stroke(
            rect,
            8.0,
            Stroke::new(1.0, Color32::from_white_alpha(50)),
            StrokeKind::Inside,
        );

        let Some(item) = item else { return };

        if let Some(ref sidc) = item.sidc {
            if let Some(tex) = sidebar_thumb(ui, sidc) {
                let inner = rect.shrink(4.0);
                ui.put(
                    inner,
                    Image::new(ImageSource::Texture(load::SizedTexture::new(
                        tex.id(),
                        inner.size(),
                    ))),
                );
                return;
            } else {
                ui.put(rect.shrink(8.0), Spinner::new());
                return;
            }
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
    }
}

pub struct SmartSidebarWidget;

impl SmartSidebarWidget {
    pub fn show(
        ui: &mut Ui,
        marker_meta: &crate::overlay::marker::MarkerMetaHandle,
        layer_manager: &crate::overlay::layer::LayerManager,
        map: &mut galileo::Map,
        plugin_bus: Option<&felrax_core::plugin::bus::PluginBus>,
        device_uid: &str,
        self_placed: Option<&crate::overlay::SelfPlacedHandle>,
    ) {
        use galileo_types::cartesian::CartesianPoint2d as _;

        let items_id = Id::new("smart_sidebar_items");
        let settings_id = Id::new("smart_sidebar_settings");

        let mut items: Vec<SmartSidebarItem> = ui
            .ctx()
            .data_mut(|d| d.get_persisted(items_id).unwrap_or_default());
        let mut settings: SmartSidebarSettings = ui
            .ctx()
            .data_mut(|d| d.get_persisted(settings_id).unwrap_or_default());

        let sel = SmartSidebar::new("smart_sidebar_main").show(ui, &mut settings, &mut items);

        if let Some(ix) = sel.item_index {
            if let Some(sidc) = items.get(ix).and_then(|it| it.sidc.clone()) {
                let mut meta = marker_meta.write();
                meta.mode = crate::overlay::marker::MarkerMode::MilSymbol;
                meta.sidc = Some(sidc);
            }
        }

        let map_rect = ui.max_rect();
        let map_drop_resp = ui.interact(map_rect, Id::new("milsym_map_drop"), Sense::hover());
        if let Some(payload) = map_drop_resp.dnd_release_payload::<MilSymbolDragPayload>() {
            if let Some(pos) = ui.input(|i| i.pointer.interact_pos()) {
                let screen_pt = galileo_types::cartesian::Point2::new(
                    (pos.x - map_rect.left()) as f64,
                    (pos.y - map_rect.top()) as f64,
                );

                if let Some(position) = map.view().screen_to_map(screen_pt) {
                    use crate::overlay::{
                        LayerType, Overlay, ShapeFeature, ShapeStyle,
                        screen_points_to_symbol_diameter_px,
                    };
                    use galileo_types::cartesian::{Size, Vector2};
                    use galileo_types::geometry::Geom;

                    let size = screen_points_to_symbol_diameter_px(map, 19.0) as f64;

                    let opts = felrax_core::milsymbol::MilSymbolOptions {
                        size,
                        text_outline_color: "white".to_string(),
                        text_outline_width: 12.0,
                        ..Default::default()
                    };
                    let sym = felrax_core::milsymbol::MilSymbol::with_options(&payload.sidc, opts);

                    let w = sym.width().ceil() as u32;
                    let h = sym.height().ceil() as u32;

                    if w > 0 && h > 0 {
                        if let Some(image) =
                            crate::overlay::marker::rasterize_svg(sym.as_svg(), w, h)
                        {
                            let (ax, ay) = sym.anchor();
                            let anchor_x = ax as f32 / w as f32;
                            let anchor_y = ay as f32 / h as f32;

                            let marker_id = Overlay::add_shape(
                                layer_manager,
                                map,
                                LayerType::Marker,
                                ShapeFeature {
                                    geom: Geom::Point(position),
                                    style: ShapeStyle::ScreenImage {
                                        image,
                                        anchor: Vector2::new(anchor_x, anchor_y),
                                        size: Size::new(w, h),
                                    },
                                },
                            );

                            if let Some(bus) = plugin_bus {
                                let device = bus.device();

                                let groups = device.active_send_groups();
                                if groups.is_empty() {
                                    return;
                                }

                                let uid = marker_id.uuid_string();
                                if let Some(sp) = self_placed {
                                    sp.write().insert(marker_id, uid.clone());
                                }
                                for group_id in groups {
                                    let env = crate::overlay::marker::feature_added_milsymbol(
                                        device_uid,
                                        &uid,
                                        position.x(),
                                        position.y(),
                                        19.0f32,
                                        &payload.sidc,
                                        group_id,
                                    );
                                    bus.publish_event(env);
                                }
                            }

                            map.redraw();
                        }
                    }
                }
            }
        }

        ui.ctx().data_mut(|d| {
            d.insert_persisted(items_id, items);
            d.insert_persisted(settings_id, settings);
        });
    }
}

fn sidebar_thumb(ui: &mut Ui, sidc: &str) -> Option<TextureHandle> {
    let cache_id = Id::new(("sidebar_thumb", sidc));
    let budget_key = Id::new("ms_sidebar_thumb_budget");

    if let Some(t) = ui.ctx().data(|d| d.get_temp::<TextureHandle>(cache_id)) {
        return Some(t);
    }

    let used: usize = ui.ctx().data(|d| d.get_temp(budget_key).unwrap_or(0));
    if used >= 4 {
        ui.ctx().request_repaint();
        return None;
    }

    let render_size = 128;
    let opts = MilSymbolOptions {
        size: render_size as f64,
        standard: DStandard::App6D,
        ..Default::default()
    };
    let sym = MilSymbol::with_options(sidc, opts);
    let svg = sym.as_svg();

    let img = crate::components::milsymbol::milsymbol_builder::rasterize_svg(&svg, render_size, render_size)
        .unwrap_or_else(|| {
            ColorImage::from_rgba_unmultiplied(
                [render_size as usize, render_size as usize],
                &vec![0u8; render_size as usize * render_size as usize * 4],
            )
        });

    let t = ui.ctx().load_texture(
        format!("ms_sidebar_thumb:{}", sidc),
        img,
        TextureOptions::LINEAR,
    );

    ui.ctx().data_mut(|d| {
        d.insert_temp(cache_id, t.clone());
        let u: usize = d.get_temp(budget_key).unwrap_or(0);
        d.insert_temp(budget_key, u + 1);
    });
    ui.ctx().request_repaint();
    Some(t)
}
