//! Map source selection and insertion for map interaction.

use crate::ui::{
    app::{AddMapFlow, FelraxUi},
    components::{
        UiTheme,
        tokens::{MAP_PLACEMENT_DOT_RADIUS, MAP_PLACEMENT_RING_RADIUS, SW},
    },
    map_render::marker_preview::marker_cursor_texture,
    panels::{FeatureToolsPickerResult, add_map_action_color, paint_add_map_action_preview},
    platform::margin::safe_rect,
    state::Panel,
    widgets::{AddMapAction, AddMapDrawing, AddObjectRadialChoice, AddObjectRadialMenu},
};
use eframe::egui::{Color32, Rect, Stroke, Ui, Vec2, pos2, vec2};
use felrax_core::felrax_message::Text;
use felrax_core::map::MapObjectPayload;
use felrax_core::{
    dispatcher::DispatcherHandle,
    felrax_message::{
        MilSymbol as FeatureMilSymbol, PhosphorIcon as FeaturePhosphorIcon, Rgba,
        feature::Geom as FeatureGeom,
    },
    map::{
        DrawMode, FeatureInput, InteractionInput, MapClickContext, MapFocusViewport, MapSymbolSize,
        MarkerStateHandle, build_feature_at, focus_map_position, lat_lon_to_web_mercator,
        quick_feature_style, quick_phosphor_icon_style,
    },
};
use galileo_types::cartesian::CartesianPoint2d as _;

#[cfg(feature = "milgraphics")]
use felrax_core::envelope::random_object_id;

#[cfg(feature = "milgraphics")]
use felrax_core::felrax_message::Feature as FeatureProto;

#[cfg(feature = "milgraphics")]
use felrax_core::{
    felrax_message::{MilGraphic as FeatureMilGraphic, Point as FeaturePoint},
    map::GraphicMode,
    milgraphics::GraphicSidc,
};

impl FelraxUi {
    pub(crate) fn apply_pending_map_focus(&mut self, ctx: &eframe::egui::Context) {
        let Some((latitude, longitude)) = self.pending_map_focus else {
            return;
        };
        let shared_map = self.map_state.shared_map();
        let Some(mut map) = shared_map.try_write() else {
            ctx.request_repaint();
            return;
        };
        focus_map_position(&mut map, latitude, longitude, None, MapFocusViewport::Panel);
        self.pending_map_focus = None;
    }

    pub(crate) fn show_add_map_radial(
        &mut self,
        ui: &mut Ui,
        dispatcher: &DispatcherHandle,
        marker_meta: &MarkerStateHandle,
    ) {
        let Some(context) = self.add_map_context else {
            return;
        };
        if self.add_map_flow == AddMapFlow::FeaturePicker {
            let action = self.feature_tools.picker_preview_action();
            self.paint_add_picker_preview(ui, context, action.as_ref());
            match self.feature_tools.take_picker_result() {
                Some(FeatureToolsPickerResult::Saved(action)) => {
                    if let Some(uid) = self.editing_feature_uid.take() {
                        self.apply_icon_edit(&uid, action, dispatcher);
                    } else {
                        self.execute_add_map_action(action, context, dispatcher, marker_meta);
                    }
                    self.add_map_context = None;
                    self.add_map_flow = AddMapFlow::Radial;
                }
                Some(FeatureToolsPickerResult::Cancelled) => {
                    self.editing_feature_uid = None;
                    self.add_map_flow = AddMapFlow::Radial;
                }
                None => {}
            }
            return;
        }
        if self.add_map_flow == AddMapFlow::SidebarPicker {
            return;
        }

        let center = if let Some(view) = self.map_state.last_rendered_view() {
            view.map_to_screen(lat_lon_to_web_mercator(context.latitude, context.longitude))
                .map(|point| self.map_rect.min + vec2(point.x() as f32, point.y() as f32))
                .unwrap_or_else(|| {
                    pos2(
                        self.map_rect.left() + context.screen_position.x() as f32,
                        self.map_rect.top() + context.screen_position.y() as f32,
                    )
                })
        } else {
            ui.ctx().request_repaint();
            pos2(
                self.map_rect.left() + context.screen_position.x() as f32,
                self.map_rect.top() + context.screen_position.y() as f32,
            )
        };
        let safe_map_rect = safe_rect(ui.ctx().content_rect(), ui.ctx().pixels_per_point());
        let settings = self.profile_store.profile().read().settings.clone();
        let response = AddObjectRadialMenu::new(
            "add_map_radial",
            safe_map_rect,
            center,
            context.latitude,
            context.longitude,
            settings.show_favorites,
            settings.coordinate_format,
        )
        .show(ui);

        match response.choice {
            Some(AddObjectRadialChoice::Task) => {
                self.tasks.start_at(context.latitude, context.longitude);
                self.menu_state.write().open_panel(Panel::Tasks);
                self.add_map_context = None;
            }
            Some(AddObjectRadialChoice::AddItems) => {
                self.feature_tools.start_add_map_picker();
                self.menu_state.write().open_panel(Panel::Marker);
                self.pending_map_focus = Some((context.latitude, context.longitude));
                self.add_map_flow = AddMapFlow::FeaturePicker;
            }
            Some(AddObjectRadialChoice::SidebarShortcut) => {
                self.menu_state.write().close_all();
                self.add_map_flow = AddMapFlow::SidebarPicker;
            }
            None => {}
        }
        if response.close {
            self.add_map_context = None;
        }
    }

    fn paint_add_picker_preview(
        &self,
        ui: &mut Ui,
        context: MapClickContext,
        action: Option<&AddMapAction>,
    ) {
        let Some(view) = self.map_state.last_rendered_view() else {
            ui.ctx().request_repaint();
            return;
        };
        let Some(center) = view
            .map_to_screen(lat_lon_to_web_mercator(context.latitude, context.longitude))
            .map(|point| self.map_rect.min + vec2(point.x() as f32, point.y() as f32))
        else {
            return;
        };
        if !self.map_rect.contains(center) {
            return;
        }

        let theme = UiTheme::tactical_dark();
        let color = action.map_or(theme.map.placement, |action| {
            add_map_action_color(action, theme.map.placement)
        });
        if let Some(action) = action {
            match action {
                AddMapAction::QuickMarker { .. } => {
                    ui.painter().circle_filled(
                        center,
                        MapSymbolSize::PliDot.render_points()
                            * self.marker_sizes.scale(self.marker_sizes.dots),
                        color,
                    );
                }
                AddMapAction::MilSymbolPreset {
                    sidc,
                    text_fields,
                    outline,
                    ..
                } => {
                    let symbol = FeatureMilSymbol {
                        sidc: sidc.clone(),
                        outline: *outline,
                        text_fields: text_fields.clone(),
                    };
                    let dpi_scale = self
                        .map_state
                        .last_rendered_view()
                        .map_or(1.0, |view| view.dpi_scale_factor());
                    if let Some(preview) =
                        marker_cursor_texture(ui, dpi_scale, &symbol, self.marker_sizes)
                    {
                        let rect = Rect::from_min_size(
                            center
                                - vec2(
                                    preview.anchor.x * preview.size.x,
                                    preview.anchor.y * preview.size.y,
                                ),
                            preview.size,
                        );
                        ui.painter().image(
                            preview.texture.id(),
                            rect,
                            Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                            theme.text,
                        );
                    }
                }
                _ => {
                    let size = match action {
                        AddMapAction::PhosphorIconPreset {
                            name, size_points, ..
                        } => {
                            MapSymbolSize::render_points_at_points(
                                MapSymbolSize::phosphor_icon_points(*size_points),
                            ) * self.marker_sizes.icon_scale(name)
                        }
                        _ => {
                            MapSymbolSize::FeatureMilSymbol.points()
                                * MapSymbolSize::FeatureMilSymbolCursorScale.points()
                                * self.marker_sizes.scale(self.marker_sizes.military)
                        }
                    };
                    paint_add_map_action_preview(
                        ui,
                        Rect::from_center_size(center, Vec2::splat(size)),
                        action,
                        color,
                    );
                }
            }
        }
        ui.painter()
            .circle_filled(center, MAP_PLACEMENT_DOT_RADIUS, color);
        ui.painter().circle_stroke(
            center,
            MAP_PLACEMENT_RING_RADIUS,
            Stroke::new(SW, theme.text),
        );
    }

    pub(crate) fn execute_add_map_action(
        &mut self,
        action: AddMapAction,
        context: MapClickContext,
        dispatcher: &DispatcherHandle,
        marker_meta: &MarkerStateHandle,
    ) {
        if matches!(&action, AddMapAction::QuickText { value, .. } if !felrax_core::text::has_map_text(value))
        {
            return;
        }
        self.feature_tools.cancel_active_placement();

        match action {
            AddMapAction::AddObject => {
                self.menu_state.write().open_panel(Panel::Marker);
            }
            AddMapAction::QuickMarker { rgba } => {
                let feature = build_feature_at(
                    context.latitude,
                    context.longitude,
                    FeatureGeom::Dot(Default::default()),
                    Some(quick_feature_style(
                        rgba,
                        false,
                        MapSymbolSize::FeatureStroke.points(),
                    )),
                );
                dispatcher.dispatch_feature(FeatureInput::Add { feature });
            }
            AddMapAction::QuickText { rgba, value, size } => {
                let feature = build_feature_at(
                    context.latitude,
                    context.longitude,
                    FeatureGeom::Text(Text { value, size }),
                    Some(quick_feature_style(
                        rgba,
                        false,
                        MapSymbolSize::FeatureStroke.points(),
                    )),
                );
                dispatcher.dispatch_feature(FeatureInput::Add { feature });
            }
            AddMapAction::QuickMilSymbol => {
                let mut meta = marker_meta.write();
                meta.select_mil_symbol();
                let builder = meta.milsymbol_builder.clone().unwrap_or_default();
                let sidc = meta.sidc.clone().unwrap_or_else(|| builder.to_sidc());
                let feature = build_feature_at(
                    context.latitude,
                    context.longitude,
                    FeatureGeom::Milsymbol(FeatureMilSymbol {
                        sidc,
                        outline: builder.outline,
                        text_fields: builder.text.to_map(),
                    }),
                    None,
                );
                meta.cancel();
                drop(meta);
                dispatcher.dispatch_feature(FeatureInput::Add { feature });
            }
            AddMapAction::PhosphorIconPreset {
                name,
                label,
                label_rgba,
                label_size,
                size_points,
                rgba,
            } => {
                let feature = build_feature_at(
                    context.latitude,
                    context.longitude,
                    FeatureGeom::PhosphorIcon(FeaturePhosphorIcon {
                        name,
                        label,
                        label_rgba: label_rgba.map(|rgba| Rgba {
                            r: rgba[0].into(),
                            g: rgba[1].into(),
                            b: rgba[2].into(),
                            a: rgba[3].into(),
                        }),
                        label_size,
                        size_points,
                    }),
                    Some(quick_phosphor_icon_style(rgba, size_points)),
                );
                dispatcher.dispatch_feature(FeatureInput::Add { feature });
            }
            AddMapAction::ImagePreset => {
                let image = marker_meta.read().image.clone();
                let Some(image) = image else {
                    return;
                };
                let feature = build_feature_at(
                    context.latitude,
                    context.longitude,
                    FeatureGeom::Image(image),
                    None,
                );
                dispatcher.dispatch_feature(FeatureInput::Add { feature });
            }
            AddMapAction::DrawingPreset {
                drawing,
                rgba,
                fill,
                stroke_width,
            } => {
                let drawing_handle = self.runtime.map_state().read().draw_meta.clone();
                let mut state = drawing_handle.write();
                state.style.color =
                    Color32::from_rgba_unmultiplied(rgba[0], rgba[1], rgba[2], rgba[3]);
                state.style.fill = fill;
                state.style.stroke_width = stroke_width;
                state.start(match drawing {
                    AddMapDrawing::Rectangle => DrawMode::Rectangle,
                    AddMapDrawing::Circle => DrawMode::Circle,
                    AddMapDrawing::Ellipse => DrawMode::Ellipse,
                    AddMapDrawing::Shape => DrawMode::Shape,
                    AddMapDrawing::Freehand => DrawMode::Freehand,
                    AddMapDrawing::Line => DrawMode::Line,
                });
                drop(state);
                dispatcher.dispatch_interaction(InteractionInput::ClearDraftPoints);
                self.keep_drawing_tools_open();
            }
            #[cfg(feature = "milgraphics")]
            AddMapAction::MilGraphicPreset {
                sidc,
                label,
                min_points,
            } => {
                if min_points <= 1 {
                    let feature = FeatureProto {
                        uid: random_object_id(),
                        pos: Some(FeaturePoint {
                            lat: context.latitude,
                            lon: context.longitude,
                        }),
                        geom: Some(FeatureGeom::Milgraphic(FeatureMilGraphic {
                            route: None,
                            drawing_resolution: 0.0,
                            width: 0.0,
                            sidc,
                            control_points: vec![FeaturePoint {
                                lat: context.latitude,
                                lon: context.longitude,
                            }],
                        })),
                        ..Default::default()
                    };
                    dispatcher.dispatch_feature(FeatureInput::Add { feature });
                } else if let Some(graphic) = graphic_sidc_from_code(&sidc) {
                    let graphic_handle = self.runtime.map_state().read().graphic_meta.clone();
                    let first_point = lat_lon_to_web_mercator(context.latitude, context.longitude);
                    let draft = {
                        let mut meta = graphic_handle.write();
                        meta.reset();
                        meta.state.graphic = graphic;
                        meta.state.label = label;
                        meta.pending.push(first_point);
                        meta.mode = GraphicMode::Placing;
                        meta.draft_input()
                    };
                    dispatcher.dispatch_interaction(draft);
                    self.keep_drawing_tools_open();
                }
            }
            AddMapAction::MilSymbolPreset {
                sidc,
                text_fields,
                outline,
                ..
            } => {
                let feature = build_feature_at(
                    context.latitude,
                    context.longitude,
                    FeatureGeom::Milsymbol(FeatureMilSymbol {
                        sidc,
                        text_fields,
                        outline,
                    }),
                    None,
                );
                dispatcher.dispatch_feature(FeatureInput::Add { feature });
            }
        }
    }

    fn keep_drawing_tools_open(&self) {
        let mut menu = self.menu_state.write();
        menu.open_panel(Panel::Marker);
        menu.show_marker_selection = false;
        menu.show_draw_selection = true;
    }

    fn apply_icon_edit(&self, uid: &str, action: AddMapAction, dispatcher: &DispatcherHandle) {
        let existing = {
            let state = self.runtime.map_state();
            let state = state.read();
            state
                .object_info
                .read()
                .get(uid)
                .and_then(|info| match &info.payload {
                    MapObjectPayload::Feature(feature) => Some(feature.clone()),
                    _ => None,
                })
        };
        let Some(mut feature) = existing else {
            return;
        };
        match action {
            AddMapAction::QuickMarker { rgba } => {
                feature.geom = Some(FeatureGeom::Dot(Default::default()));
                feature.style = Some(quick_feature_style(
                    rgba,
                    false,
                    MapSymbolSize::FeatureStroke.points(),
                ));
            }
            AddMapAction::QuickText { rgba, value, size } => {
                feature.geom = Some(FeatureGeom::Text(Text { value, size }));
                feature.style = Some(quick_feature_style(
                    rgba,
                    false,
                    MapSymbolSize::FeatureStroke.points(),
                ));
            }
            AddMapAction::PhosphorIconPreset {
                name,
                label,
                label_rgba,
                label_size,
                size_points,
                rgba,
            } => {
                feature.geom = Some(FeatureGeom::PhosphorIcon(FeaturePhosphorIcon {
                    name,
                    label,
                    label_rgba: label_rgba.map(|rgba| Rgba {
                        r: rgba[0].into(),
                        g: rgba[1].into(),
                        b: rgba[2].into(),
                        a: rgba[3].into(),
                    }),
                    label_size,
                    size_points,
                }));
                feature.style = Some(quick_phosphor_icon_style(rgba, size_points));
            }
            AddMapAction::MilSymbolPreset {
                sidc,
                text_fields,
                outline,
                ..
            } => {
                feature.geom = Some(FeatureGeom::Milsymbol(FeatureMilSymbol {
                    sidc,
                    outline,
                    text_fields,
                }));
                feature.style = None;
            }
            _ => return,
        }
        dispatcher.dispatch_feature(FeatureInput::Update { feature });
    }
}

#[cfg(feature = "milgraphics")]
fn graphic_sidc_from_code(sidc: &str) -> Option<GraphicSidc> {
    GraphicSidc::from_code(sidc)
}
