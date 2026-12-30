//! Radial menu interaction for map interaction.

use crate::ui::app::AddMapFlow;
use crate::ui::app::FelraxUi;
use crate::ui::platform::margin::safe_rect;
use crate::ui::state::Panel;
use crate::ui::widgets::{
    Confirmation, ConfirmationResult, RadialAction, RadialTarget, SelectObjectRadialMenu,
    marker_radial_items,
};
use eframe::egui::{Id, Ui, pos2, vec2};
use felrax_core::felrax_message::feature::Geom;
use felrax_core::tak::tak_server_contact_chat_id;
use felrax_core::{
    dispatcher::DispatcherHandle,
    group::GroupId,
    map::{
        ChatInput, FeatureInput, InteractionInput, MapClickContext, MapObjectInfo,
        MapObjectPayload, lat_lon_to_web_mercator, web_mercator_to_lat_lon,
    },
    profile::CoordinateFormat,
};
use galileo_types::cartesian::CartesianPoint2d as _;
use galileo_types::cartesian::Point2;
use std::sync::Arc;

#[cfg(feature = "milgraphics")]
use crate::ui::map_interaction::graphic_editor::editable_graphic;

const RADIAL_SELECTION_SNAPSHOT_ID: &str = "felrax_radial_selection_snapshot";
const RADIAL_PROFILE_SNAPSHOT_ID: &str = "felrax_radial_profile_snapshot";

#[derive(Clone)]
struct RadialProfileSnapshot {
    enabled_groups: Vec<GroupId>,
    coordinate_format: CoordinateFormat,
    confirm_map_object_delete: bool,
}

impl Default for RadialProfileSnapshot {
    fn default() -> Self {
        Self {
            enabled_groups: Vec::new(),
            coordinate_format: CoordinateFormat::default(),
            confirm_map_object_delete: true,
        }
    }
}

#[derive(Clone)]
struct RadialObjectSnapshot {
    revision: Option<u64>,
    is_pli: bool,
    info: Option<Arc<MapObjectInfo>>,
}

impl FelraxUi {
    pub(crate) fn show_radial_menu(&mut self, ui: &mut Ui, dispatcher: &DispatcherHandle) {
        if self
            .selection_ui
            .pending_selection_position
            .try_read()
            .is_some_and(|position| position.is_some())
        {
            self.radial_menu_uid = None;
            ui.ctx()
                .request_repaint_after(web_time::Duration::from_millis(16));
            return;
        }

        if let Some(uid) = self.pending_map_object_delete.clone() {
            match (Confirmation {
                id: "delete_map_object_confirmation",
                title: "Delete map object?",
                message: "This removes the object from your map. Objects you own are also deleted from their shared groups.",
                confirm_label: "Delete object",
                destructive: true,
            })
            .show(ui.ctx())
            {
                Some(ConfirmationResult::Confirmed) => {
                    self.delete_map_object(&uid, dispatcher);
                    self.pending_map_object_delete = None;
                    dispatcher.dispatch_interaction(InteractionInput::ClearSelection);
                }
                Some(ConfirmationResult::Cancelled) => {
                    self.pending_map_object_delete = None;
                }
                None => {}
            }
            return;
        }

        let profile_snapshot_id = ui.make_persistent_id(RADIAL_PROFILE_SNAPSHOT_ID);
        let cached_profile_snapshot = ui
            .ctx()
            .data(|data| data.get_temp::<RadialProfileSnapshot>(profile_snapshot_id));
        let profile_snapshot = if let Some(profile) = self.runtime.profile().try_read() {
            let snapshot = RadialProfileSnapshot {
                enabled_groups: profile
                    .groups
                    .entries
                    .values()
                    .filter(|group| group.enabled)
                    .map(|group| group.id)
                    .collect(),
                coordinate_format: profile.settings.coordinate_format,
                confirm_map_object_delete: profile.settings.confirm_map_object_delete,
            };
            ui.ctx().data_mut(|data| {
                data.insert_temp(profile_snapshot_id, snapshot.clone());
            });
            snapshot
        } else {
            ui.ctx()
                .request_repaint_after(web_time::Duration::from_millis(16));
            cached_profile_snapshot.unwrap_or_default()
        };

        let map_state = self.runtime.map_state();
        let self_uid = self.cached_uid.clone();
        let updated_selection = (|| {
            let uids = self.selection_ui.selected_features.try_read()?.clone();
            let position = *self.selection_ui.selection_screen_position.try_read()?;
            let coordinates = *self.selection_ui.selection_coordinates.try_read()?;
            Some(position.map(|position| (uids, position, coordinates)))
        })();
        let selection = if let Some(selection) = updated_selection {
            ui.ctx().data_mut(|data| {
                data.insert_temp(Id::unique(RADIAL_SELECTION_SNAPSHOT_ID), selection.clone());
            });
            selection
        } else {
            ui.ctx()
                .request_repaint_after(web_time::Duration::from_millis(16));
            ui.ctx()
                .data(|data| {
                    data.get_temp::<Option<(Vec<String>, Point2, Option<(f64, f64)>)>>(Id::unique(
                        RADIAL_SELECTION_SNAPSHOT_ID,
                    ))
                })
                .flatten()
        };
        let Some((uids, position, coordinates)) = selection else {
            if let Some(uid) = self.radial_menu_uid.take() {
                log::trace!("Radial menu closed for uid={uid}");
            }
            return;
        };

        let info_is_stale = self.object_info.active_uid().is_some_and(|active_uid| {
            uids.len() != 1 || uids.first().is_none_or(|uid| uid != active_uid)
        });
        if info_is_stale {
            self.object_info.close();
        }

        if uids.len() > 1 {
            self.radial_menu_uid = None;
            self.show_object_chooser(ui, dispatcher, &uids, position, coordinates, &self_uid);
            return;
        }

        let Some(uid) = uids.first().cloned() else {
            self.radial_menu_uid = None;
            return;
        };
        let object_snapshot_id = ui.make_persistent_id(("radial_object_snapshot", uid.as_str()));
        let cached_object_snapshot = ui
            .ctx()
            .data(|data| data.get_temp::<RadialObjectSnapshot>(object_snapshot_id));
        let updated_object_snapshot = (|| {
            let pli = self.selection_ui.pli.try_read()?;
            let objects = self.selection_ui.object_info.try_read()?;
            let (revision, info) = objects
                .get_with_revision(&uid)
                .map(|(info, revision)| {
                    let info = cached_object_snapshot
                        .as_ref()
                        .filter(|snapshot| snapshot.revision == Some(revision))
                        .and_then(|snapshot| snapshot.info.clone())
                        .unwrap_or_else(|| Arc::new(info.clone()));
                    (Some(revision), Some(info))
                })
                .unwrap_or((None, None));
            Some(RadialObjectSnapshot {
                revision,
                is_pli: pli.get(&uid).is_some(),
                info,
            })
        })();
        let object_snapshot = if let Some(snapshot) = updated_object_snapshot {
            ui.ctx().data_mut(|data| {
                data.insert_temp(object_snapshot_id, snapshot.clone());
            });
            snapshot
        } else {
            ui.ctx()
                .request_repaint_after(web_time::Duration::from_millis(16));
            let Some(snapshot) = cached_object_snapshot else {
                return;
            };
            snapshot
        };
        let is_pli = object_snapshot.is_pli;
        let is_self = uid == self_uid;
        let object_info = object_snapshot.info;
        let chat_uid = uid
            .strip_prefix("tak:")
            .and_then(|contact_uid| {
                object_info
                    .as_ref()?
                    .tak_server_ids
                    .first()
                    .map(|server_id| tak_server_contact_chat_id(server_id, contact_uid))
            })
            .unwrap_or_else(|| uid.clone());
        let chat_unread = if is_pli {
            let unread = self
                .selection_ui
                .chat
                .try_read()
                .map(|chat| chat.is_unread(&uid) || chat.is_unread(&chat_uid));
            if unread.is_none() {
                ui.ctx()
                    .request_repaint_after(web_time::Duration::from_millis(16));
            }
            unread.unwrap_or(false)
        } else {
            false
        };
        let object_position = object_info.as_ref().and_then(|info| info.focus_position());
        let can_send_feature = object_info.as_ref().is_some_and(|info| {
            info.sender_uid == self_uid
                && profile_snapshot
                    .enabled_groups
                    .iter()
                    .any(|group| !info.groups.contains(group))
                && matches!(&info.payload, MapObjectPayload::Feature(_))
        });
        let can_move_feature = object_info.as_ref().is_some_and(|info| {
            info.sender_uid == self_uid
                && matches!(
                    &info.payload,
                    MapObjectPayload::Feature(feature)
                        if matches!(
                            feature.geom.as_ref(),
                            Some(
                                Geom::Dot(_)
                                    | Geom::Text(_)
                                    | Geom::PhosphorIcon(_)
                                    | Geom::Image(_)
                                    | Geom::Milsymbol(_)
                            )
                        )
                )
        });
        #[cfg(feature = "milgraphics")]
        let can_edit_graphic = object_info
            .as_ref()
            .is_some_and(|info| match &info.payload {
                MapObjectPayload::Feature(feature) if info.sender_uid == self_uid => {
                    editable_graphic(feature).is_some()
                }
                _ => false,
            });
        #[cfg(not(feature = "milgraphics"))]
        let can_edit_graphic = false;
        let can_edit_feature = object_info.as_ref().is_some_and(|info| {
            info.sender_uid == self_uid
                && matches!(
                    &info.payload,
                    MapObjectPayload::Feature(feature)
                        if matches!(
                            feature.geom.as_ref(),
                            Some(
                                Geom::Dot(_)
                                    | Geom::Text(_)
                                    | Geom::PhosphorIcon(_)
                                    | Geom::Milsymbol(_)
                            )
                        )
                )
        });

        if self.radial_menu_uid.as_deref() != Some(uid.as_str()) {
            log::trace!(
                "Radial menu opened for uid={uid}, kind={}, screen_position={position:?}",
                if is_self {
                    "self marker"
                } else if is_pli {
                    "PLI"
                } else {
                    "feature"
                }
            );
            self.radial_menu_uid = Some(uid.clone());
        }

        let anchor = if is_pli && !is_self {
            self.selected_pli_point(ui, &uid)
        } else {
            object_position.map(|(lat, lon)| lat_lon_to_web_mercator(lat, lon))
        };
        let coordinates = if is_pli && !is_self {
            anchor.map(web_mercator_to_lat_lon).or(coordinates)
        } else {
            coordinates
        };
        let desired = anchor
            .and_then(|point| {
                self.map_state
                    .last_rendered_view()?
                    .map_to_screen(point)
                    .map(|point| self.map_rect.min + vec2(point.x() as f32, point.y() as f32))
            })
            .unwrap_or_else(|| {
                pos2(
                    self.map_rect.left() + position.x() as f32,
                    self.map_rect.top() + position.y() as f32,
                )
            });
        let target = if is_self {
            RadialTarget::SelfMarker
        } else if is_pli {
            RadialTarget::Pli
        } else {
            RadialTarget::Feature
        };
        let items = marker_radial_items(
            target,
            can_send_feature,
            can_edit_feature || can_edit_graphic,
            is_self || can_move_feature,
        );
        let radial_id = Id::unique(("map_radial_menu", uid.as_str()));
        let result = SelectObjectRadialMenu::new(
            radial_id,
            safe_rect(ui.ctx().content_rect(), ui.ctx().pixels_per_point()),
            desired,
            &items,
            coordinates,
            profile_snapshot.coordinate_format,
        )
        .with_chat_unread(chat_unread)
        .show(ui);

        let close = match result.clicked_action {
            Some(RadialAction::Info) => {
                log::trace!("Radial menu Info clicked for uid={uid}");
                self.object_info.open(uid);
                true
            }
            Some(RadialAction::Chat) if is_pli => {
                let Some(chat) = self.selection_ui.chat.try_read() else {
                    ui.ctx()
                        .request_repaint_after(web_time::Duration::from_millis(16));
                    return;
                };
                let chat_is_open = chat.active_uid.as_deref() == Some(chat_uid.as_str());
                drop(chat);

                if chat_is_open {
                    log::trace!("Radial menu closing Chat for PLI uid={uid}");
                    dispatcher.dispatch_chat(ChatInput::Close);
                } else {
                    log::trace!("Radial menu opening Chat for PLI uid={uid}");
                    dispatcher.dispatch_chat(ChatInput::Open { uid: chat_uid });
                }
                true
            }
            Some(RadialAction::Delete) if target != RadialTarget::SelfMarker => {
                if profile_snapshot.confirm_map_object_delete {
                    self.pending_map_object_delete = Some(uid);
                } else {
                    self.delete_map_object(&uid, dispatcher);
                }
                true
            }
            Some(RadialAction::Send) if can_send_feature => {
                if let Some(MapObjectInfo {
                    payload: MapObjectPayload::Feature(feature),
                    ..
                }) = object_info.as_deref()
                {
                    let Some(mut pending) = self.selection_ui.pending_feature_shares.try_write()
                    else {
                        ui.ctx().request_repaint();
                        return;
                    };
                    if !pending.iter().any(|queued| queued.uid == feature.uid) {
                        pending.push_back(feature.clone());
                    }
                }
                true
            }
            #[cfg(feature = "milgraphics")]
            Some(RadialAction::Edit) if can_edit_graphic => {
                if let Some(MapObjectInfo {
                    payload: MapObjectPayload::Feature(feature),
                    ..
                }) = object_info.as_deref()
                {
                    self.start_graphic_editor(feature, dispatcher);
                }
                true
            }
            Some(RadialAction::Edit) if can_edit_feature => {
                if let Some(MapObjectInfo {
                    payload: MapObjectPayload::Feature(feature),
                    ..
                }) = object_info.as_deref()
                    && self.feature_tools.start_icon_editor(feature)
                    && let Some((latitude, longitude)) = object_position
                {
                    self.add_map_context = Some(MapClickContext {
                        screen_position: position,
                        latitude,
                        longitude,
                    });
                    self.add_map_flow = AddMapFlow::FeaturePicker;
                    self.editing_feature_uid = Some(uid.clone());
                    self.menu_state.write().open_panel(Panel::Marker);
                }
                true
            }
            Some(RadialAction::Move) if can_move_feature => {
                self.pending_feature_move = Some(uid.clone());
                true
            }
            Some(RadialAction::Move) if is_self => {
                let Some(state) = map_state.try_read() else {
                    ui.ctx().request_repaint();
                    return;
                };
                self.pending_feature_move = None;
                self.manual_location_placement = true;
                state.set_manual_location_mode(true);
                self.add_map_context = None;
                self.add_map_flow = AddMapFlow::Radial;
                true
            }
            Some(_) => false,
            None => result.menu_clicked,
        };

        if close || result.close {
            log::trace!("Radial menu requested selection clear");
            dispatcher.dispatch_interaction(InteractionInput::ClearSelection);
        }
    }

    pub(crate) fn delete_map_object(&mut self, uid: &str, dispatcher: &DispatcherHandle) {
        dispatcher.dispatch_feature(FeatureInput::Remove {
            uid: uid.to_owned(),
        });
    }
}
