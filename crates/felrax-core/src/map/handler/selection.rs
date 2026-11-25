//! Map object selection for map handler.

use crate::{
    dispatcher::DispatcherHandle,
    map::{MapClickContext, MapStateHandle, controller::InteractionInput, web_mercator_to_lat_lon},
    profile::ProfileHandle,
    ui_profile::compact_ui,
};
use galileo::control::MouseButton;
use galileo::{
    Map,
    control::{EventPropagation, UserEvent, UserEventHandler},
};
use parking_lot::RwLock;

pub struct SelectionHandler {
    dispatcher: DispatcherHandle,
    map_state: MapStateHandle,
    profile: ProfileHandle,
    cached_self_uid: RwLock<String>,
}

impl SelectionHandler {
    pub fn new(
        dispatcher: DispatcherHandle,
        map_state: MapStateHandle,
        profile: ProfileHandle,
    ) -> Self {
        let cached_self_uid = profile
            .try_read()
            .map(|profile| profile.identity.uid.clone())
            .unwrap_or_default();
        Self {
            dispatcher,
            map_state,
            profile,
            cached_self_uid: RwLock::new(cached_self_uid),
        }
    }
}

impl UserEventHandler for SelectionHandler {
    fn handle(&self, event: &UserEvent, map: &mut Map) -> EventPropagation {
        let UserEvent::Click(_button, click) = event else {
            return EventPropagation::Propagate;
        };

        let coordinates = map
            .view()
            .screen_to_map(click.screen_pointer_position)
            .map(web_mercator_to_lat_lon);

        let manual_location_click = self.map_state.try_read().is_some_and(|state| {
            state.is_manual_location_mode() && (compact_ui() || *_button == MouseButton::Left)
        });

        if manual_location_click {
            if let Some((latitude, longitude)) = coordinates {
                self.dispatcher
                    .dispatch_interaction(InteractionInput::ClearSelectionFromMap {
                        context: Some(MapClickContext {
                            screen_position: click.screen_pointer_position,
                            latitude,
                            longitude,
                        }),
                    });
            }
            return EventPropagation::Stop;
        }

        if !compact_ui()
            && *_button == MouseButton::Right
            && let Some((latitude, longitude)) = coordinates
        {
            self.dispatcher
                .dispatch_interaction(InteractionInput::OpenAddMenu {
                    context: MapClickContext {
                        screen_position: click.screen_pointer_position,
                        latitude,
                        longitude,
                    },
                });
            return EventPropagation::Stop;
        }

        if !compact_ui() && *_button != MouseButton::Left {
            return EventPropagation::Propagate;
        }

        log::trace!(
            "Map selection click received at screen position {:?}",
            click.screen_pointer_position
        );

        let self_uid = if let Some(profile) = self.profile.try_read() {
            let self_uid = profile.identity.uid.clone();
            self.cached_self_uid.write().clone_from(&self_uid);
            self_uid
        } else {
            self.cached_self_uid.read().clone()
        };
        let accepted = self
            .dispatcher
            .dispatch_interaction(InteractionInput::HitTestAndSelect {
                screen_position: click.screen_pointer_position,
                coordinates,
                self_uid,
                enqueued_at: web_time::Instant::now(),
                empty_click_context: coordinates.map(|(latitude, longitude)| MapClickContext {
                    screen_position: click.screen_pointer_position,
                    latitude,
                    longitude,
                }),
                add_menu_on_empty: compact_ui(),
            });
        if !accepted {
            log::warn!("Map selection click was rejected by the dispatcher");
        } else {
            log::trace!(
                "Map selection hit-test queued at screen position {:?}",
                click.screen_pointer_position
            );
        }
        EventPropagation::Propagate
    }
}

pub fn create_selection_handler(
    dispatcher: DispatcherHandle,
    map_state: MapStateHandle,
    profile: ProfileHandle,
) -> SelectionHandler {
    SelectionHandler::new(dispatcher, map_state, profile)
}
