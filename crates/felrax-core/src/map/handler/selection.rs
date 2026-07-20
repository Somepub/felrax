use crate::{
    dispatcher::DispatcherHandle,
    map::{controller::InteractionInput, renderer::RendererHandle},
};
use galileo::{
    Map,
    control::{EventPropagation, UserEvent, UserEventHandler},
};

pub struct SelectionHandler {
    dispatcher: DispatcherHandle,
    renderer: RendererHandle,
    self_uid: String,
}

impl SelectionHandler {
    pub fn new(dispatcher: DispatcherHandle, renderer: RendererHandle, self_uid: String) -> Self {
        Self {
            dispatcher,
            renderer,
            self_uid,
        }
    }
}

impl UserEventHandler for SelectionHandler {
    fn handle(&self, event: &UserEvent, map: &mut Map) -> EventPropagation {
        let UserEvent::Click(_, click) = event else {
            return EventPropagation::Propagate;
        };

        log::info!(
            "Map selection click received at screen position {:?}",
            click.screen_pointer_position
        );

        let uids = {
            let renderer = self.renderer.read();
            renderer.features_at_screen_position(map, click.screen_pointer_position, &self.self_uid)
        };

        if uids.is_empty() {
            log::info!(
                "Map selection found no PLI or feature at screen position {:?}",
                click.screen_pointer_position
            );
            self.dispatcher
                .dispatch_interaction(InteractionInput::ClearSelection);

            return EventPropagation::Propagate;
        }

        log::info!("Map selection dispatching selected uids={uids:?}");

        self.dispatcher
            .dispatch_interaction(InteractionInput::Select {
                uids,
                screen_position: click.screen_pointer_position,
            });

        EventPropagation::Stop
    }
}

pub fn create_selection_handler(
    dispatcher: DispatcherHandle,
    renderer: RendererHandle,
    self_uid: String,
) -> SelectionHandler {
    SelectionHandler::new(dispatcher, renderer, self_uid)
}
