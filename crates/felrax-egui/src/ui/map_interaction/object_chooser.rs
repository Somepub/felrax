//! Map object chooser for map interaction.

use felrax_core::coordinates::format_coordinates;
use felrax_core::time::format_device_last_report;

use felrax_core::felrax_message::drawing::Kind;
use felrax_core::felrax_message::feature::Geom;

use crate::ui::app::FelraxUi;
use crate::ui::{
    components::{ComponentButtons, ComponentIcons, UiIcon, UiTheme, tokens::*},
    format::short_object_id,
};
use eframe::egui::{
    Align2, Area, Color32, FontId, Frame as EguiFrame, Margin, Order, Rect, ScrollArea, Sense,
    Stroke, Ui, Vec2, pos2, vec2,
};
use felrax_core::profile::CoordinateFormat;
use felrax_core::ui_profile;
use felrax_core::{
    dispatcher::DispatcherHandle,
    map::{InteractionInput, MapClickContext, MapObjectInfo, MapObjectPayload},
};
use galileo_types::cartesian::Point2;

const OBJECT_CHOOSER_PROFILE_SNAPSHOT_ID: &str = "felrax_object_chooser_profile_snapshot";
const OBJECT_CHOOSER_CHOICES_SNAPSHOT_ID: &str = "felrax_object_chooser_choices_snapshot";

type ObjectChooserChoice = (
    String,
    String,
    String,
    String,
    String,
    bool,
    bool,
    UiIcon,
    Color32,
);

#[derive(Clone, Default)]
struct ObjectChooserProfileSnapshot {
    group_names: Vec<(u128, String)>,
    coordinate_format: CoordinateFormat,
}

#[derive(Clone)]
struct ObjectChooserChoicesSnapshot {
    uids: Vec<String>,
    choices: Vec<ObjectChooserChoice>,
}

impl FelraxUi {
    pub(crate) fn show_object_chooser(
        &mut self,
        ui: &mut Ui,
        dispatcher: &DispatcherHandle,
        uids: &[String],
        position: Point2,
        click_coordinates: Option<(f64, f64)>,
        self_uid: &str,
    ) {
        let map_state = self.runtime.map_state();
        let theme = UiTheme::tactical_dark();
        let profile_snapshot_id = ui.make_persistent_id(OBJECT_CHOOSER_PROFILE_SNAPSHOT_ID);
        let profile_snapshot = if let Some(profile) = self.runtime.profile().try_read() {
            let snapshot = ObjectChooserProfileSnapshot {
                group_names: profile
                    .groups
                    .entries
                    .values()
                    .map(|group| (group.id, group.name.clone()))
                    .collect(),
                coordinate_format: profile.settings.coordinate_format,
            };
            ui.ctx().data_mut(|data| {
                data.insert_temp(profile_snapshot_id, snapshot.clone());
            });
            snapshot
        } else {
            ui.ctx()
                .request_repaint_after(web_time::Duration::from_millis(16));
            ui.ctx()
                .data(|data| data.get_temp::<ObjectChooserProfileSnapshot>(profile_snapshot_id))
                .unwrap_or_default()
        };
        let group_names = profile_snapshot.group_names;
        let coordinate_format = profile_snapshot.coordinate_format;
        let updated_choices = map_state.try_read().and_then(|state| {
            state.object_info.try_read().map(|info| {
                let choices = uids
                    .iter()
                    .map(|uid| {
                        let entry = info.get(uid);
                        let (name, kind, icon, accent, report_ts) =
                            match entry.map(|entry| &entry.payload) {
                                Some(MapObjectPayload::SelfMarker(pli)) => (
                                    pli.callsign.clone(),
                                    "Self marker".to_owned(),
                                    UiIcon::Crosshair,
                                    theme.map.self_marker,
                                    entry.map_or(pli.ts, MapObjectInfo::last_report_at),
                                ),
                                Some(MapObjectPayload::Pli(pli)) => (
                                    pli.callsign.clone(),
                                    "PLI".to_owned(),
                                    UiIcon::Compass,
                                    theme.map.pli,
                                    entry.map_or(pli.ts, MapObjectInfo::last_report_at),
                                ),
                                Some(MapObjectPayload::Feature(feature)) => {
                                    let (kind, icon, accent) = match feature.geom.as_ref() {
                                        Some(Geom::Milsymbol(_)) => {
                                            ("Military symbol", UiIcon::MapPin, theme.map.marker)
                                        }
                                        Some(Geom::Milgraphic(_)) => {
                                            ("Military graphic", UiIcon::Line, theme.map.drawing)
                                        }
                                        Some(Geom::Dot(_)) => {
                                            ("Marker", UiIcon::MapPin, theme.map.marker)
                                        }
                                        Some(Geom::PhosphorIcon(_)) => {
                                            ("Icon marker", UiIcon::Star, theme.map.marker)
                                        }
                                        Some(Geom::Image(_)) => {
                                            ("Image", UiIcon::Image, theme.map.marker)
                                        }
                                        Some(Geom::Rectangle(_)) => {
                                            ("Rectangle", UiIcon::Rect, theme.map.drawing)
                                        }
                                        Some(Geom::Circle(_)) => {
                                            ("Circle", UiIcon::Circle, theme.map.drawing)
                                        }
                                        Some(Geom::Drawing(drawing)) => {
                                            match Kind::try_from(drawing.kind).ok() {
                                                Some(Kind::Ellipse) => {
                                                    ("Ellipse", UiIcon::Circle, theme.map.drawing)
                                                }
                                                Some(Kind::Shape) => {
                                                    ("Shape", UiIcon::Hexagon, theme.map.drawing)
                                                }
                                                Some(Kind::Freehand) => {
                                                    ("Freehand", UiIcon::Pencil, theme.map.drawing)
                                                }
                                                Some(Kind::Line) => {
                                                    ("Line", UiIcon::Line, theme.map.drawing)
                                                }
                                                _ => ("Drawing", UiIcon::Line, theme.map.drawing),
                                            }
                                        }
                                        Some(Geom::Text(_)) => {
                                            ("Text", UiIcon::Text, theme.map.drawing)
                                        }
                                        None => ("Feature", UiIcon::Cube, theme.map.marker),
                                    };
                                    (
                                        kind.to_owned(),
                                        kind.to_owned(),
                                        icon,
                                        accent,
                                        entry.map_or(0, |entry| entry.updated_at),
                                    )
                                }
                                None if uid == self_uid => (
                                    "My location".to_owned(),
                                    "Self marker".to_owned(),
                                    UiIcon::Crosshair,
                                    theme.map.self_marker,
                                    0,
                                ),
                                None => (
                                    short_object_id(uid),
                                    "Map object".to_owned(),
                                    UiIcon::MapPin,
                                    theme.map.marker,
                                    0,
                                ),
                            };
                        let group = entry
                            .and_then(|entry| entry.groups.first())
                            .and_then(|id| {
                                group_names
                                    .iter()
                                    .find(|(group_id, _)| group_id == id)
                                    .map(|(_, name)| name.clone())
                            })
                            .unwrap_or_else(|| "Public".to_owned());
                        let last_report = if report_ts == 0 {
                            "just now".to_owned()
                        } else {
                            format_device_last_report(report_ts).0
                        };
                        let is_mine = entry.is_some_and(|entry| entry.internal) || uid == self_uid;
                        let can_focus = entry.is_some_and(|entry| entry.focus_position().is_some());
                        (
                            uid.clone(),
                            name,
                            kind,
                            group,
                            last_report,
                            is_mine,
                            can_focus,
                            icon,
                            accent,
                        )
                    })
                    .collect::<Vec<_>>();
                let complete = uids
                    .iter()
                    .all(|uid| uid == self_uid || info.get(uid).is_some());
                (choices, complete)
            })
        });
        let choices_snapshot_id = ui.make_persistent_id(OBJECT_CHOOSER_CHOICES_SNAPSHOT_ID);
        let cached_choices = || {
            ui.ctx().data(|data| {
                data.get_temp::<ObjectChooserChoicesSnapshot>(choices_snapshot_id)
                    .filter(|snapshot| snapshot.uids == uids)
                    .map(|snapshot| snapshot.choices)
            })
        };
        let choices = match updated_choices {
            Some((choices, true)) => {
                ui.ctx().data_mut(|data| {
                    data.insert_temp(
                        choices_snapshot_id,
                        ObjectChooserChoicesSnapshot {
                            uids: uids.to_vec(),
                            choices: choices.clone(),
                        },
                    );
                });
                choices
            }
            Some((choices, false)) => {
                ui.ctx()
                    .request_repaint_after(web_time::Duration::from_millis(16));
                cached_choices().unwrap_or(choices)
            }
            None => {
                ui.ctx()
                    .request_repaint_after(web_time::Duration::from_millis(16));
                cached_choices().unwrap_or_else(|| {
                    uids.iter()
                        .map(|uid| {
                            (
                                uid.clone(),
                                short_object_id(uid),
                                "Map object".to_owned(),
                                "Loading".to_owned(),
                                "Loading object details".to_owned(),
                                false,
                                false,
                                UiIcon::Cube,
                                theme.map.marker,
                            )
                        })
                        .collect()
                })
            }
        };

        ui.ctx()
            .request_repaint_after(web_time::Duration::from_secs(1));
        let width = (self.map_rect.width() - S12 * 2.0).clamp(MAP_CHOOSER_MIN_W, MAP_CHOOSER_MAX_W);

        let visible_choice_count = if ui_profile::compact_ui() {
            choices.len() + 1
        } else {
            choices.len()
        };

        let desired_list_height = (visible_choice_count.min(5) as f32 * 72.0).max(72.0);
        let height = (84.0 + desired_list_height)
            .min(self.map_rect.height() - 24.0)
            .max(156.0);
        let list_height = (height - 84.0).max(72.0);
        let card_rect = Rect::from_center_size(self.map_rect.center(), vec2(width, height));
        let mut close = false;
        let mut chosen = None;

        let mut add_here = false;

        Area::new(ui.make_persistent_id("map_object_chooser"))
            .order(Order::Foreground)
            .fixed_pos(self.map_rect.min)
            .show(ui.ctx(), |ui| {
                let full_rect = self.map_rect;
                ui.set_min_size(full_rect.size());
                ui.painter().rect_filled(full_rect, 0.0, theme.map.scrim);
                let scrim = ui.interact(
                    full_rect,
                    ui.scope_id().with("object_chooser_scrim"),
                    Sense::click(),
                );

                let local_card = card_rect;
                ui.scope_builder(eframe::egui::UiBuilder::new().max_rect(local_card), |ui| {
                    EguiFrame::new()
                        .fill(theme.bg)
                        .stroke(Stroke::new(SW, theme.border))
                        .corner_radius(R14)
                        .shadow(eframe::egui::epaint::Shadow {
                            offset: [0, 6],
                            blur: 18,
                            spread: 0,
                            color: theme.map.shadow,
                        })
                        .show(ui, |ui| {
                            ui.set_width(width);
                            let (header_rect, _) = ui.allocate_exact_size(
                                vec2(width, MAP_CHOOSER_HEADER_H),
                                Sense::hover(),
                            );
                            ui.painter().line_segment(
                                [header_rect.left_bottom(), header_rect.right_bottom()],
                                Stroke::new(SW, theme.border),
                            );
                            let icon_rect = Rect::from_center_size(
                                pos2(header_rect.left() + 29.0, header_rect.center().y),
                                Vec2::splat(30.0),
                            );
                            ui.painter().rect_filled(icon_rect, 7.0, theme.primary_soft);
                            ui.painter().rect_stroke(
                                icon_rect,
                                7.0,
                                Stroke::new(SW, theme.border_active),
                                eframe::egui::StrokeKind::Inside,
                            );
                            ComponentIcons::paint(
                                ui,
                                icon_rect.center(),
                                UiIcon::Stack,
                                theme.text,
                                15.0,
                            );
                            ui.painter().text(
                                pos2(header_rect.left() + 51.0, header_rect.top() + 17.0),
                                Align2::LEFT_CENTER,
                                format!("{} objects here", choices.len()),
                                FontId::proportional(FM),
                                theme.text,
                            );
                            ui.painter().text(
                                pos2(header_rect.left() + 51.0, header_rect.top() + 37.0),
                                Align2::LEFT_CENTER,
                                click_coordinates.map_or_else(
                                    || "Choose an object to inspect".to_owned(),
                                    |(lat, lon)| format_coordinates(coordinate_format, lat, lon),
                                ),
                                FontId::proportional(S11),
                                theme.text_muted,
                            );
                            let close_rect = Rect::from_center_size(
                                pos2(header_rect.right() - 23.0, header_rect.center().y),
                                Vec2::splat(30.0),
                            );
                            close = ComponentButtons::icon_button(
                                ui,
                                close_rect,
                                theme,
                                UiIcon::Close,
                                ui.scope_id().with("close_map_object_chooser"),
                            );

                            EguiFrame::new()
                                .inner_margin(Margin::same(11))
                                .show(ui, |ui| {
                                    ScrollArea::vertical()
                                        .max_height(list_height)
                                        .show(ui, |ui| {
                                            for (
                                                uid,
                                                name,
                                                kind,
                                                group,
                                                last_report,
                                                is_mine,
                                                can_focus,
                                                icon,
                                                accent,
                                            ) in &choices
                                            {
                                                let (rect, response) = ui.allocate_exact_size(
                                                    vec2(ui.available_width(), MAP_CHOOSER_ROW_H),
                                                    Sense::click(),
                                                );
                                                ui.painter().rect_filled(
                                                    rect,
                                                    R11,
                                                    if response.hovered() {
                                                        theme.secondary_hover
                                                    } else {
                                                        theme.secondary
                                                    },
                                                );
                                                ui.painter().rect_stroke(
                                                    rect,
                                                    R11,
                                                    Stroke::new(SW, theme.border),
                                                    eframe::egui::StrokeKind::Inside,
                                                );
                                                let type_icon = Rect::from_center_size(
                                                    pos2(rect.left() + 33.0, rect.center().y),
                                                    Vec2::splat(MAP_CHOOSER_PREVIEW_SIZE),
                                                );
                                                ui.painter().rect_filled(
                                                    type_icon,
                                                    9.0,
                                                    Color32::from_rgba_unmultiplied(
                                                        accent.r(),
                                                        accent.g(),
                                                        accent.b(),
                                                        38,
                                                    ),
                                                );
                                                ui.painter().rect_stroke(
                                                    type_icon,
                                                    9.0,
                                                    Stroke::new(
                                                        MAP_CHOOSER_PREVIEW_BORDER_W,
                                                        *accent,
                                                    ),
                                                    eframe::egui::StrokeKind::Inside,
                                                );
                                                ComponentIcons::paint(
                                                    ui,
                                                    type_icon.center(),
                                                    *icon,
                                                    *accent,
                                                    22.0,
                                                );
                                                let text_x = rect.left() + 63.0;
                                                let badge_rect = is_mine.then(|| {
                                                    Rect::from_min_size(
                                                        pos2(
                                                            rect.right() - 48.0,
                                                            rect.top() + 12.0,
                                                        ),
                                                        vec2(
                                                            MAP_CHOOSER_BADGE_SIZE.0,
                                                            MAP_CHOOSER_BADGE_SIZE.1,
                                                        ),
                                                    )
                                                });
                                                let name_clip = Rect::from_min_max(
                                                    pos2(text_x, rect.top()),
                                                    pos2(
                                                        badge_rect
                                                            .map_or(rect.right() - 8.0, |badge| {
                                                                badge.left() - 7.0
                                                            }),
                                                        rect.top() + 34.0,
                                                    ),
                                                );
                                                ui.painter().with_clip_rect(name_clip).text(
                                                    pos2(text_x, rect.top() + 21.0),
                                                    Align2::LEFT_CENTER,
                                                    name,
                                                    FontId::proportional(FM),
                                                    theme.text,
                                                );
                                                if let Some(badge_rect) = badge_rect {
                                                    ui.painter().rect_filled(
                                                        badge_rect,
                                                        3.0,
                                                        theme.primary_soft,
                                                    );
                                                    ui.painter().rect_stroke(
                                                        badge_rect,
                                                        3.0,
                                                        Stroke::new(SW, theme.border_active),
                                                        eframe::egui::StrokeKind::Inside,
                                                    );
                                                    ui.painter().text(
                                                        badge_rect.center(),
                                                        Align2::CENTER_CENTER,
                                                        "MINE",
                                                        FontId::proportional(F9),
                                                        theme.text,
                                                    );
                                                }
                                                ui.painter().text(
                                                    pos2(text_x, rect.top() + 43.0),
                                                    Align2::LEFT_CENTER,
                                                    format!("{kind}  ·  {group}  ·  {last_report}"),
                                                    FontId::proportional(S11),
                                                    *accent,
                                                );
                                                if response.clicked() {
                                                    chosen = Some((uid.clone(), *can_focus));
                                                }
                                                ui.add_space(8.0);
                                            }

                                            if ui_profile::compact_ui() {
                                                let (rect, response) = ui.allocate_exact_size(
                                                    vec2(
                                                        ui.available_width(),
                                                        MAP_CHOOSER_ADD_ROW_H,
                                                    ),
                                                    Sense::click(),
                                                );
                                                ui.painter().rect_filled(
                                                    rect,
                                                    R11,
                                                    if response.hovered() {
                                                        theme.primary_soft
                                                    } else {
                                                        theme.secondary
                                                    },
                                                );
                                                ComponentIcons::paint(
                                                    ui,
                                                    pos2(rect.left() + 28.0, rect.center().y),
                                                    UiIcon::Plus,
                                                    theme.primary,
                                                    20.0,
                                                );
                                                ui.painter().text(
                                                    pos2(rect.left() + 52.0, rect.center().y),
                                                    Align2::LEFT_CENTER,
                                                    "Add object here",
                                                    FontId::proportional(F13),
                                                    theme.text,
                                                );
                                                add_here |= response.clicked();
                                            }
                                        });
                                });
                        });
                });

                close |= scrim.clicked()
                    && !local_card.contains(scrim.interact_pointer_pos().unwrap_or_default());
            });

        if add_here {
            if let Some((latitude, longitude)) = click_coordinates {
                self.add_map_context = Some(MapClickContext {
                    screen_position: position,
                    latitude,
                    longitude,
                });
            }
            dispatcher.dispatch_interaction(InteractionInput::ClearSelection);
        } else if let Some((uid, can_focus)) = chosen {
            log::trace!("Map object chooser selected uid={uid}");
            let mut radial_position = position;

            if can_focus && let Some(view) = self.map_state.last_rendered_view() {
                let view_size = view.size();
                radial_position = Point2::new(view_size.half_width(), view_size.half_height());
            }

            dispatcher.dispatch_interaction(InteractionInput::Select {
                uids: vec![uid],
                screen_position: radial_position,
                coordinates: click_coordinates,
            });
        } else if close || ui.input(|input| input.key_pressed(eframe::egui::Key::Escape)) {
            dispatcher.dispatch_interaction(InteractionInput::ClearSelection);
        }
    }
}
