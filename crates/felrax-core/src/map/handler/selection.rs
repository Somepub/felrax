use crate::{
    dispatcher::DispatcherHandle,
    map::{
        MapClickContext, MapStateHandle, controller::InteractionInput, renderer::RendererHandle,
        web_mercator_to_lat_lon,
    },
};
#[cfg(not(any(target_os = "android", feature = "android-preview")))]
use galileo::control::MouseButton;
use galileo::{
    Map,
    control::{EventPropagation, UserEvent, UserEventHandler},
};

pub struct SelectionHandler {
    dispatcher: DispatcherHandle,
    renderer: RendererHandle,
    map_state: MapStateHandle,
    self_uid: String,
}

impl SelectionHandler {
    pub fn new(
        dispatcher: DispatcherHandle,
        renderer: RendererHandle,
        map_state: MapStateHandle,
        self_uid: String,
    ) -> Self {
        Self {
            dispatcher,
            renderer,
            map_state,
            self_uid,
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

        #[cfg(not(any(target_os = "android", feature = "android-preview")))]
        let manual_location_click =
            *_button == MouseButton::Left && self.map_state.read().is_manual_location_mode();

        #[cfg(any(target_os = "android", feature = "android-preview"))]
        let manual_location_click = self.map_state.read().is_manual_location_mode();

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

        #[cfg(not(any(target_os = "android", feature = "android-preview")))]
        if *_button == MouseButton::Right {
            if let Some((latitude, longitude)) = coordinates {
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
        }

        #[cfg(not(any(target_os = "android", feature = "android-preview")))]
        if *_button != MouseButton::Left {
            return EventPropagation::Propagate;
        }

        log::trace!(
            "Map selection click received at screen position {:?}",
            click.screen_pointer_position
        );

        let uids = {
            let renderer = self.renderer.read();
            renderer.features_at_screen_position(map, click.screen_pointer_position, &self.self_uid)
        };

        if uids.is_empty() {
            log::trace!(
                "Map selection found no PLI or feature at screen position {:?}",
                click.screen_pointer_position
            );

            #[cfg(any(target_os = "android", feature = "android-preview"))]
            if let Some((latitude, longitude)) = coordinates {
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

            let context = coordinates.map(|(latitude, longitude)| MapClickContext {
                screen_position: click.screen_pointer_position,
                latitude,
                longitude,
            });
            self.dispatcher
                .dispatch_interaction(InteractionInput::ClearSelectionFromMap { context });

            return EventPropagation::Propagate;
        }

        log::trace!("Map selection dispatching selected uids={uids:?}");

        self.dispatcher
            .dispatch_interaction(InteractionInput::Select {
                uids,
                screen_position: click.screen_pointer_position,
                coordinates,
            });

        EventPropagation::Stop
    }
}

pub fn create_selection_handler(
    dispatcher: DispatcherHandle,
    renderer: RendererHandle,
    map_state: MapStateHandle,
    self_uid: String,
) -> SelectionHandler {
    SelectionHandler::new(dispatcher, renderer, map_state, self_uid)
}
