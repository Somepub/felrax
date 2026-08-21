use crate::ui::components::tokens::*;
mod actions;
mod areas;
mod lines;
mod points;
mod preview;

use crate::{
    UiStateHandle,
    ui::components::{
        ButtonContent, ButtonVariant, ComponentButtons, ComponentIcons, ComponentLayout,
        ComponentMedia, ComponentPanelControls, DEFAULT_HEADER_H, PANEL_CONTROL_GAP,
        PANEL_CONTROL_SIZE, PanelControlItem, ResponsivePanel, UiIcon, UiTheme,
        paint_named_phosphor_icon, paint_portrait_handle,
    },
    ui::widgets::{AddMapAction, AddMapDrawing},
};
use eframe::egui::{
    self, Align, Align2, Color32, FontId, Frame, Id, Layout, Margin, Rect, RichText, ScrollArea,
    Sense, Shape, Stroke, Ui, UiBuilder, pos2, vec2,
};
use felrax_core::{
    dispatcher::DispatcherHandle,
    felrax_message::{Feature, feature::Geom},
    map::{
        DrawMode, DrawingStateHandle, GraphicMetaHandle, GraphicMode, InteractionInput,
        MarkerLabelSize, MarkerMode, MarkerStateHandle,
    },
    milgraphics::GraphicSidc,
    milsymbol::{Affiliation, DStandard, MilSymbol, MilSymbolBuilderState, MilSymbolTextState},
};
use preview::{
    action_display_label, action_icon_fallback, feature_preview_chip, graphic_icon,
    paint_feature_preview, style_row,
};
pub(crate) use preview::{add_map_action_color, paint_add_map_action_preview};

const TOOL_CHIP_H: f32 = 48.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
enum FeatureType {
    Points,
    Lines,
    Areas,
}

const PANEL_CONTROLS: [PanelControlItem<FeatureType>; 3] = [
    PanelControlItem {
        value: FeatureType::Points,
        icon: UiIcon::Circle,
        label: "Markers",
    },
    PanelControlItem {
        value: FeatureType::Lines,
        icon: UiIcon::Line,
        label: "Drawings",
    },
    PanelControlItem {
        value: FeatureType::Areas,
        icon: UiIcon::Rect,
        label: "Areas",
    },
];

pub struct FeatureToolsPanel {
    menu_state: UiStateHandle,
    drawing: DrawingStateHandle,
    graphic_meta: GraphicMetaHandle,
    marker_meta: MarkerStateHandle,
    dispatcher: DispatcherHandle,
    options_scroll_requested: bool,
    favorites_enabled: bool,
    mode: FeatureToolsMode,
    picker_result: Option<FeatureToolsPickerResult>,
    phosphor_search: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FeatureToolsMode {
    Placement,
    AddMapPicker,
    EditFeature,
}

#[derive(Debug, Clone)]
pub enum FeatureToolsPickerResult {
    Saved(AddMapAction),
    Cancelled,
}

impl FeatureToolsPanel {
    pub fn new(
        menu_state: UiStateHandle,
        drawing: DrawingStateHandle,
        graphic_meta: GraphicMetaHandle,
        marker_meta: MarkerStateHandle,
        dispatcher: DispatcherHandle,
    ) -> Self {
        Self {
            menu_state,
            drawing,
            graphic_meta,
            marker_meta,
            dispatcher,
            options_scroll_requested: false,
            favorites_enabled: true,
            mode: FeatureToolsMode::Placement,
            picker_result: None,
            phosphor_search: String::new(),
        }
    }

    pub fn start_add_map_picker(&mut self) {
        self.cancel_active_placement();
        self.mode = FeatureToolsMode::AddMapPicker;
        self.picker_result = None;
    }

    pub fn start_icon_editor(&mut self, feature: &Feature) -> bool {
        let Some(geom) = feature.geom.as_ref() else {
            return false;
        };
        if !matches!(
            geom,
            Geom::Dot(_) | Geom::Text(_) | Geom::PhosphorIcon(_) | Geom::Milsymbol(_)
        ) {
            return false;
        }
        self.start_add_map_picker();
        self.mode = FeatureToolsMode::EditFeature;
        let mut marker = self.marker_meta.write();
        if let Some(rgba) = feature.style.as_ref().and_then(|style| style.rgba.as_ref()) {
            marker.style.color = Color32::from_rgba_unmultiplied(
                rgba.r as u8,
                rgba.g as u8,
                rgba.b as u8,
                rgba.a as u8,
            );
        }
        match geom {
            Geom::Dot(_) => marker.select_dot(),
            Geom::Text(text) => {
                marker.select_text();
                marker.text_value = text.value.clone();
                marker.text_size = MarkerLabelSize::from_wire_value(text.size);
            }
            Geom::PhosphorIcon(icon) => {
                marker.select_phosphor_icon(icon.name.clone());
                marker.phosphor_label = icon.label.clone();
                marker.phosphor_label_size = MarkerLabelSize::from_wire_value(icon.label_size);
                if let Some(rgba) = icon.label_rgba.as_ref() {
                    marker.phosphor_label_color = Color32::from_rgba_unmultiplied(
                        rgba.r as u8,
                        rgba.g as u8,
                        rgba.b as u8,
                        rgba.a as u8,
                    );
                }
            }
            Geom::Milsymbol(symbol) => {
                let clean = symbol.sidc.replace('-', "");
                let bytes = clean.as_bytes();
                let mut builder = MilSymbolBuilderState::default();
                if bytes.len() >= 16 && bytes.iter().all(u8::is_ascii_digit) {
                    builder.context = bytes[2] as char;
                    builder.sid = bytes[3] as char;
                    builder.symbol_set = clean[4..6].to_owned();
                    builder.status = bytes[6] as char;
                    builder.hq_tf_dummy = bytes[7] as char;
                    builder.echelon_mobility = clean[8..10].to_owned();
                    builder.main_icon_code6 = clean[10..16].to_owned();
                }
                builder.standard = DStandard::from_wire_value(symbol.standard);
                builder.text = MilSymbolTextState::from_map(&symbol.text_fields);
                marker.milsymbol_builder = Some(builder);
                marker.set_sidc(symbol.sidc.clone());
            }
            _ => unreachable!("editable geometry checked above"),
        }
        drop(marker);
        self.options_scroll_requested = true;
        true
    }

    pub fn set_favorites_enabled(&mut self, enabled: bool) {
        self.favorites_enabled = enabled;
    }

    pub fn take_picker_result(&mut self) -> Option<FeatureToolsPickerResult> {
        self.picker_result.take()
    }

    pub fn picker_preview_action(&self) -> Option<AddMapAction> {
        self.is_picker()
            .then(|| self.current_add_map_action())
            .flatten()
    }

    pub fn show(&mut self, ui: &mut Ui) {
        if !self.wants_show() {
            let drawing_active = self.drawing.read().mode != DrawMode::None;
            let marker_active = self.marker_meta.read().mode != MarkerMode::None;
            let graphic_active = self.graphic_meta.read().mode != GraphicMode::None;

            if drawing_active || marker_active || graphic_active {
                self.cancel_drawing();
                self.marker_meta.write().cancel();
                self.cancel_graphic();
            }
            return;
        }

        let tab_id = Id::new("feature_tools_selected_tab");
        let default_tab = self.default_tab();

        let mut tab = ui
            .ctx()
            .data(|data| data.get_temp(tab_id).unwrap_or(default_tab));

        if self.is_picker() {
            let screen = ui.ctx().content_rect();
            egui::Area::new(Id::new("feature_tools_picker_backdrop"))
                .order(egui::Order::Middle)
                .fixed_pos(screen.min)
                .show(ui.ctx(), |ui| {
                    ui.set_min_size(screen.size());
                    let rect = Rect::from_min_size(ui.min_rect().min, screen.size());
                    ui.interact(
                        rect,
                        Id::new("feature_tools_picker_block_map"),
                        Sense::click(),
                    );
                });
        }

        ResponsivePanel::new("feature_tools_overlay").show(ui, |ui, panel| {
            let full = panel.rect;
            let theme = panel.theme;

            if panel.portrait {
                paint_portrait_handle(ui, full, theme);
            }

            self.show_main(ui, full, theme, &mut tab);
        });

        ui.ctx().data_mut(|data| data.insert_temp(tab_id, tab));
    }

    fn wants_show(&self) -> bool {
        let menu = self.menu_state.read();

        menu.show_marker_selection || menu.show_draw_selection
    }

    fn is_picker(&self) -> bool {
        matches!(
            self.mode,
            FeatureToolsMode::AddMapPicker | FeatureToolsMode::EditFeature
        )
    }

    fn default_tab(&self) -> FeatureType {
        let menu = self.menu_state.read();

        if menu.show_marker_selection {
            FeatureType::Points
        } else if menu.show_draw_selection {
            FeatureType::Lines
        } else if self.graphic_meta.read().mode != GraphicMode::None {
            FeatureType::Areas
        } else {
            FeatureType::Points
        }
    }

    fn set_tab_flags(&self, tab: FeatureType) {
        let mut menu = self.menu_state.write();

        match tab {
            FeatureType::Points => {
                menu.show_marker_selection = true;
                menu.show_draw_selection = false;
            }
            FeatureType::Lines | FeatureType::Areas => {
                menu.show_marker_selection = false;
                menu.show_draw_selection = true;
            }
        }
    }

    fn show_main(&mut self, ui: &mut Ui, rect: Rect, theme: UiTheme, tab: &mut FeatureType) {
        let add_map_picker = self.is_picker();
        #[cfg(target_os = "android")]
        let keyboard_compact = rect.width() > rect.height()
            && felrax_core::platform::ime::keyboard_inset_bottom_px() > 0;
        #[cfg(not(target_os = "android"))]
        let keyboard_compact = false;

        let header_height = if keyboard_compact {
            42.0
        } else {
            DEFAULT_HEADER_H
        };
        let header_rect =
            Rect::from_min_max(rect.min, pos2(rect.right(), rect.top() + header_height));

        let active_status = (!add_map_picker)
            .then(|| self.active_placement_status())
            .flatten();
        let status_height = if active_status.is_some() {
            if keyboard_compact { 24.0 } else { 30.0 }
        } else {
            0.0
        };
        let status_rect = Rect::from_min_max(
            pos2(rect.left(), header_rect.bottom()),
            pos2(rect.right(), header_rect.bottom() + status_height),
        );
        let footer_height = if add_map_picker { 58.0 } else { 0.0 };
        let body_rect = Rect::from_min_max(
            pos2(rect.left(), status_rect.bottom()),
            pos2(rect.right(), rect.bottom() - footer_height),
        );
        let footer_rect = Rect::from_min_max(pos2(rect.left(), body_rect.bottom()), rect.max);

        self.show_header(
            ui,
            header_rect,
            theme,
            tab,
            add_map_picker,
            keyboard_compact,
        );
        if let Some(status) = active_status {
            self.show_active_status(ui, status_rect, theme, &status);
        }
        self.show_body(ui, body_rect, theme, tab, keyboard_compact);
        if add_map_picker {
            self.show_picker_footer(ui, footer_rect, theme);
        }
    }

    fn show_picker_footer(&mut self, ui: &mut Ui, rect: Rect, theme: UiTheme) {
        ui.painter().rect_filled(rect, 0.0, theme.header);
        ui.painter()
            .hline(rect.x_range(), rect.top(), Stroke::new(SW, theme.border));

        let button_width = ((rect.width() - 44.0) * 0.5).max(72.0);
        let cancel_rect = Rect::from_min_size(
            pos2(rect.left() + 16.0, rect.top() + 12.0),
            vec2(button_width, 34.0),
        );
        let save_rect = Rect::from_min_size(
            pos2(cancel_rect.right() + 12.0, cancel_rect.top()),
            vec2(button_width, 34.0),
        );

        if ComponentButtons::button(
            ui,
            cancel_rect,
            theme,
            "Cancel",
            Id::new("feature_tools_picker_cancel"),
            ButtonVariant::Secondary,
            ButtonContent::Text,
            true,
        ) {
            self.finish_picker(FeatureToolsPickerResult::Cancelled);
            return;
        }

        let selected = self.current_add_map_action();
        let commit_label = if self.mode == FeatureToolsMode::EditFeature {
            "Apply changes"
        } else {
            "Add to map"
        };
        if ComponentButtons::button(
            ui,
            save_rect,
            theme,
            commit_label,
            Id::new("feature_tools_picker_save"),
            ButtonVariant::Primary,
            ButtonContent::Text,
            selected.is_some(),
        ) && let Some(action) = selected
        {
            self.finish_picker(FeatureToolsPickerResult::Saved(action));
        }
    }

    fn finish_picker(&mut self, result: FeatureToolsPickerResult) {
        self.picker_result = Some(result);
        self.mode = FeatureToolsMode::Placement;
        self.dismiss();
    }

    fn show_active_status(&mut self, ui: &mut Ui, rect: Rect, theme: UiTheme, status: &str) {
        let alert = egui::Color32::from_rgb(245, 72, 82);
        ui.painter().rect_filled(
            rect,
            0.0,
            egui::Color32::from_rgba_unmultiplied(78, 16, 22, 238),
        );
        ui.painter()
            .hline(rect.x_range(), rect.bottom() - 0.5, Stroke::new(SW, alert));
        let cancel_rect =
            Rect::from_center_size(pos2(rect.right() - 35.0, rect.center().y), vec2(58.0, 21.0));
        ui.painter()
            .with_clip_rect(Rect::from_min_max(
                rect.min,
                pos2(cancel_rect.left() - 4.0, rect.bottom()),
            ))
            .text(
                pos2(rect.left() + 14.0, rect.center().y),
                Align2::LEFT_CENTER,
                status,
                FontId::proportional(F9),
                alert,
            );
        if ComponentButtons::button(
            ui,
            cancel_rect,
            theme,
            "Cancel",
            Id::new("feature_tools_cancel_placement"),
            ButtonVariant::Secondary,
            ButtonContent::Text,
            true,
        ) {
            self.cancel_active_placement();
        }
    }

    fn show_header(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        theme: UiTheme,
        tab: &mut FeatureType,
        add_map_picker: bool,
        compact: bool,
    ) {
        let mut header_ui = ui.new_child(
            UiBuilder::new()
                .max_rect(rect)
                .layout(Layout::left_to_right(Align::Min)),
        );

        header_ui.painter().rect_filled(rect, 0.0, theme.header);

        header_ui.painter().hline(
            rect.x_range(),
            rect.bottom() - 0.5,
            Stroke::new(SW, theme.border_soft),
        );

        let icon_size = if compact { 28.0 } else { 34.0 };
        let icon_rect = Rect::from_min_size(
            pos2(
                rect.left() + 16.0,
                if compact {
                    rect.center().y - icon_size * 0.5
                } else {
                    rect.top() + 21.0
                },
            ),
            vec2(icon_size, icon_size),
        );

        header_ui
            .painter()
            .rect_filled(icon_rect, 8.0, theme.primary_soft);

        header_ui.painter().rect_stroke(
            icon_rect,
            8.0,
            Stroke::new(SW, theme.border),
            egui::StrokeKind::Inside,
        );

        ComponentIcons::paint(
            &mut header_ui,
            icon_rect.center(),
            UiIcon::Crosshair,
            theme.text,
            if compact { F13 } else { HEADER_ICON },
        );

        let controls_width = if compact {
            0.0
        } else {
            PANEL_CONTROLS.len() as f32 * PANEL_CONTROL_SIZE
                + PANEL_CONTROLS.len().saturating_sub(1) as f32 * PANEL_CONTROL_GAP
        };
        let close_left = rect.right() - if compact { 48.0 } else { 52.0 };
        let title_clip = Rect::from_min_max(
            pos2(icon_rect.right() + 10.0, rect.top()),
            pos2(
                (close_left - controls_width - 16.0).max(icon_rect.right() + 10.0),
                rect.bottom(),
            ),
        );
        let title_painter = header_ui.painter().with_clip_rect(title_clip);
        title_painter.text(
            pos2(
                icon_rect.right() + 10.0,
                if compact {
                    rect.center().y
                } else {
                    rect.top() + 30.0
                },
            ),
            Align2::LEFT_CENTER,
            if add_map_picker {
                "Choose Item"
            } else {
                "Feature Tools"
            },
            FontId::proportional(FHEADER),
            theme.text,
        );

        if !compact {
            title_painter.text(
                pos2(icon_rect.right() + 10.0, rect.top() + 49.0),
                Align2::LEFT_CENTER,
                if add_map_picker {
                    "Configure it, then Save".to_owned()
                } else {
                    self.subtitle(*tab)
                },
                FontId::proportional(FS),
                theme.text_muted,
            );
        }

        let close_rect = Rect::from_min_size(
            pos2(
                rect.right() - if compact { 48.0 } else { 52.0 },
                if compact {
                    rect.center().y - 16.0
                } else {
                    rect.top() + 22.0
                },
            ),
            if compact {
                vec2(32.0, 32.0)
            } else {
                vec2(36.0, 36.0)
            },
        );

        let controls_rect = Rect::from_center_size(
            pos2(
                close_rect.left() - 8.0 - controls_width * 0.5,
                rect.center().y,
            ),
            vec2(controls_width, PANEL_CONTROL_SIZE),
        );
        let mut controls_ui = ui.new_child(
            UiBuilder::new()
                .max_rect(controls_rect)
                .layout(Layout::left_to_right(Align::Center)),
        );
        if !compact
            && ComponentPanelControls::selection(
                &mut controls_ui,
                theme,
                "feature_tools_tab",
                tab,
                &PANEL_CONTROLS,
            )
        {
            self.cancel_drawing();
            self.marker_meta.write().cancel();
            self.cancel_graphic();
            self.set_tab_flags(*tab);
        }

        if ComponentButtons::button(
            &mut header_ui,
            close_rect,
            theme,
            "",
            Id::new("feature_tools_close"),
            ButtonVariant::Secondary,
            ButtonContent::IconOnly(UiIcon::Close),
            true,
        ) {
            if add_map_picker {
                self.finish_picker(FeatureToolsPickerResult::Cancelled);
            } else {
                self.close_all();
            }
        }
    }

    fn show_body(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        theme: UiTheme,
        tab: &mut FeatureType,
        compact: bool,
    ) {
        let mut body_ui = ui.new_child(
            UiBuilder::new()
                .max_rect(rect)
                .layout(Layout::top_down(Align::Min)),
        );

        body_ui.painter().rect_filled(rect, 0.0, theme.bg);

        Frame::new()
            .fill(theme.bg)
            .inner_margin(Margin {
                left: 16,
                right: 0,
                top: 0,
                bottom: 0,
            })
            .show(&mut body_ui, |ui| {
                let body_width = (rect.width() - 16.0).max(0.0);

                ui.set_min_width(body_width);
                ui.set_max_width(body_width);

                ScrollArea::vertical()
                    .id_salt("feature_tools_scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());

                        Frame::new()
                            .inner_margin(Margin {
                                left: 0,
                                right: 34,
                                top: if compact { 4 } else { 14 },
                                bottom: if compact { 4 } else { 18 },
                            })
                            .show(ui, |ui| {
                                ui.set_min_width(ui.available_width());

                                if compact
                                    && ComponentPanelControls::selection(
                                        ui,
                                        theme,
                                        "feature_tools_tab_compact",
                                        tab,
                                        &PANEL_CONTROLS,
                                    )
                                {
                                    self.cancel_drawing();
                                    self.marker_meta.write().cancel();
                                    self.cancel_graphic();
                                    self.set_tab_flags(*tab);
                                }
                                if compact {
                                    ui.add_space(S10);
                                }
                                match *tab {
                                    FeatureType::Points => self.points_body(ui, theme),
                                    FeatureType::Lines => self.lines_body(ui, theme),
                                    FeatureType::Areas => self.areas_body(ui, theme),
                                }

                                if self.marker_meta.read().mode != MarkerMode::MilSymbol
                                    && let Some(action) = self.current_add_map_action()
                                {
                                    ui.add_space(22.0);
                                    self.show_action_preview(ui, theme, action);
                                }

                                #[cfg(target_os = "android")]
                                {
                                    if felrax_core::platform::ime::keyboard_inset_bottom_px() > 0
                                        && let Some(focused_id) =
                                            ui.memory(|memory| memory.focused())
                                        && let Some(focused) = ui.ctx().read_response(focused_id)
                                        && ui.min_rect().intersects(focused.rect)
                                    {
                                        ui.scroll_to_rect(
                                            focused.rect.expand2(vec2(0.0, 12.0)),
                                            Some(Align::Max),
                                        );
                                    }
                                }
                            });
                    });
            });
    }

    fn show_action_preview(&self, ui: &mut Ui, theme: UiTheme, action: AddMapAction) {
        ComponentLayout::section_title(ui, theme, "PREVIEW");
        ui.add_space(10.0);

        Frame::new()
            .fill(theme.secondary)
            .stroke(Stroke::new(SW, theme.border))
            .corner_radius(10.0)
            .inner_margin(Margin::same(12))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal(|ui| {
                    let (preview_rect, _) =
                        ui.allocate_exact_size(vec2(86.0, 86.0), Sense::hover());
                    ui.painter()
                        .rect_filled(preview_rect, 8.0, theme.primary_soft);
                    paint_feature_preview(
                        ui,
                        preview_rect.shrink(8.0),
                        &action,
                        action_icon_fallback(&action),
                        theme.text,
                    );

                    ui.add_space(12.0);
                    ui.vertical(|ui| {
                        ui.add_space(16.0);
                        ui.label(
                            RichText::new(action_display_label(&action))
                                .size(13.0)
                                .strong()
                                .color(theme.text),
                        );
                    });
                });
            });
    }
}
