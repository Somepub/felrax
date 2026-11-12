//! Radial menu interaction for map interaction.

use crate::ui::app::AddMapFlow;
use crate::ui::app::FelraxUi;
use crate::ui::state::Panel;
use crate::ui::widgets::{
    Confirmation, ConfirmationResult, RadialAction, RadialTarget, SelectObjectRadialMenu,
    marker_radial_items,
};
use eframe::egui::{Id, Ui, pos2, vec2};
use felrax_core::{
    dispatcher::DispatcherHandle,
    map::{
        ChatInput, FeatureInput, InteractionInput, MapClickContext, MapObjectInfo,
        MapObjectPayload, lat_lon_to_web_mercator,
    },
};
use galileo_types::cartesian::CartesianPoint2d as _;

impl FelraxUi {
    pub(crate) fn show_radial_menu(&mut self, ui: &mut Ui, dispatcher: &DispatcherHandle) {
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

        let map_state = self.runtime.map_state();
        let self_uid = self.runtime.profile().read().identity.uid.clone();
        let selection = {
            let state = map_state.read();
            let uids = state.selected_features.read().clone();
            let position = *state.selection_screen_position.read();
            let coordinates = *state.selection_coordinates.read();
            position.map(|position| (uids, position, coordinates))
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
        let (is_pli, is_self, object_info) = {
            let state = map_state.read();
            let is_pli = state.pli.read().get(&uid).is_some();
            let is_self = uid == self_uid;
            let object_info = state.object_info.read().get(&uid).cloned();
            (is_pli, is_self, object_info)
        };
        let chat_uid = uid
            .strip_prefix("tak:")
            .and_then(|contact_uid| {
                object_info
                    .as_ref()?
                    .tak_server_ids
                    .first()
                    .map(|server_id| {
                        felrax_core::tak::tak_server_contact_chat_id(server_id, contact_uid)
                    })
            })
            .unwrap_or_else(|| uid.clone());
        let chat_unread = is_pli && {
            let chat = map_state.read().chat.clone();
            let chat = chat.read();
            chat.is_unread(&uid) || chat.is_unread(&chat_uid)
        };
        let object_position = object_info.as_ref().and_then(MapObjectInfo::focus_position);
        let sendable_groups = {
            let profile = self.runtime.profile();
            let profile = profile.read();
            profile
                .groups
                .entries
                .values()
                .filter(|group| group.enabled)
                .map(|group| group.id)
                .collect::<Vec<_>>()
        };
        let feature_to_send = object_info.as_ref().and_then(|info| {
            if info.sender_uid != self_uid
                || !sendable_groups
                    .iter()
                    .any(|group| !info.groups.contains(group))
            {
                return None;
            }
            match &info.payload {
                felrax_core::map::MapObjectPayload::Feature(feature) => Some(feature.clone()),
                _ => None,
            }
        });
        let owned_movable_feature = object_info.as_ref().and_then(|info| {
            if info.sender_uid != self_uid {
                return None;
            }
            match &info.payload {
                MapObjectPayload::Feature(feature)
                    if matches!(
                        feature.geom.as_ref(),
                        Some(
                            felrax_core::felrax_message::feature::Geom::Dot(_)
                                | felrax_core::felrax_message::feature::Geom::Text(_)
                                | felrax_core::felrax_message::feature::Geom::PhosphorIcon(_)
                                | felrax_core::felrax_message::feature::Geom::Image(_)
                                | felrax_core::felrax_message::feature::Geom::Milsymbol(_)
                        )
                    ) =>
                {
                    Some(feature.clone())
                }
                _ => None,
            }
        });
        let editable_feature = owned_movable_feature.clone().filter(|feature| {
            matches!(
                feature.geom.as_ref(),
                Some(
                    felrax_core::felrax_message::feature::Geom::Dot(_)
                        | felrax_core::felrax_message::feature::Geom::Text(_)
                        | felrax_core::felrax_message::feature::Geom::PhosphorIcon(_)
                        | felrax_core::felrax_message::feature::Geom::Milsymbol(_)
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

        let desired = object_position
            .and_then(|(lat, lon)| {
                let shared_map = self.map_state.shared_map();
                let map = shared_map.try_read()?;
                map.view()
                    .map_to_screen(lat_lon_to_web_mercator(lat, lon))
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
            feature_to_send.is_some(),
            editable_feature.is_some(),
            is_self || owned_movable_feature.is_some(),
        );
        let radial_id = Id::unique(("map_radial_menu", uid.as_str()));
        let coordinate_format = self
            .profile_store
            .profile()
            .read()
            .settings
            .coordinate_format;
        let result = SelectObjectRadialMenu::new(
            radial_id,
            self.map_rect,
            desired,
            &items,
            coordinates,
            coordinate_format,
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
                let chat_is_open = {
                    let map_state = self.runtime.map_state();
                    let state = map_state.read();
                    let chat = state.chat.read();
                    chat.active_uid.as_deref() == Some(chat_uid.as_str())
                };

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
                if self
                    .profile_store
                    .profile()
                    .read()
                    .settings
                    .confirm_map_object_delete
                {
                    self.pending_map_object_delete = Some(uid);
                } else {
                    self.delete_map_object(&uid, dispatcher);
                }
                true
            }
            Some(RadialAction::Send) if feature_to_send.is_some() => {
                if let Some(feature) = feature_to_send {
                    let pending = map_state.read().pending_feature_shares.clone();
                    if !pending
                        .read()
                        .iter()
                        .any(|queued| queued.uid == feature.uid)
                    {
                        pending.write().push_back(feature);
                    }
                }
                true
            }
            Some(RadialAction::Edit) if editable_feature.is_some() => {
                if let Some(feature) = editable_feature {
                    if self.feature_tools.start_icon_editor(&feature) {
                        if let Some((latitude, longitude)) = object_position {
                            self.add_map_context = Some(MapClickContext {
                                screen_position: position,
                                latitude,
                                longitude,
                            });
                            self.add_map_flow = AddMapFlow::FeaturePicker;
                            self.editing_feature_uid = Some(uid.clone());
                            self.menu_state.write().open_panel(Panel::Marker);
                        }
                    }
                }
                true
            }
            Some(RadialAction::Move) if owned_movable_feature.is_some() => {
                self.pending_feature_move = Some(uid.clone());
                true
            }
            Some(RadialAction::Move) if is_self => {
                self.pending_feature_move = None;
                self.manual_location_placement = true;
                map_state.read().set_manual_location_mode(true);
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
        let self_uid = self.runtime.profile().read().identity.uid.clone();
        let map_state = self.runtime.map_state();
        let hide_remote_feature = {
            let state = map_state.read();
            state
                .object_info
                .read()
                .get(uid)
                .is_some_and(|info| info.is_remote_feature(&self_uid))
        };

        if hide_remote_feature {
            self.storage.deleted_feature_uids.insert(uid.to_owned());
            log::trace!("Radial menu locally deleting remote object uid={uid}");
        } else {
            self.storage.deleted_feature_uids.remove(uid);
            log::trace!("Radial menu deleting owned feature uid={uid}");
        }
        dispatcher.dispatch_feature(FeatureInput::Remove {
            uid: uid.to_owned(),
        });
    }
}
