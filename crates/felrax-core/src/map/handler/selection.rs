use crate::{
    dispatcher::DispatcherHandle,
    map::{controller::InteractionInput, renderer::RendererHandle},
};
use galileo::{
    Map,
    control::{EventPropagation, UserEvent, UserEventHandler},
};

pub struct SelectionHandler<F>
where
    F: Fn(Vec<String>) + Send + Sync + 'static,
{
    dispatcher: DispatcherHandle,
    renderer: RendererHandle,
    on_feature_selected: F,
}

impl<F> SelectionHandler<F>
where
    F: Fn(Vec<String>) + Send + Sync + 'static,
{
    pub fn new(
        dispatcher: DispatcherHandle,
        renderer: RendererHandle,
        on_feature_selected: F,
    ) -> Self {
        Self {
            dispatcher,
            renderer,
            on_feature_selected,
        }
    }
}

impl<F> UserEventHandler for SelectionHandler<F>
where
    F: Fn(Vec<String>) + Send + Sync + 'static,
{
    fn handle(&self, event: &UserEvent, map: &mut Map) -> EventPropagation {
        let UserEvent::Click(_, click) = event else {
            return EventPropagation::Propagate;
        };

        let Some(position) = map.view().screen_to_map(click.screen_pointer_position) else {
            return EventPropagation::Stop;
        };

        let uid = {
            let renderer = self.renderer.read();
            renderer.feature_at_position(map, position)
        };

        let Some(uid) = uid else {
            self.dispatcher
                .dispatch_interaction(InteractionInput::ClearSelection);

            return EventPropagation::Propagate;
        };

        let uids = vec![uid];

        self.dispatcher
            .dispatch_interaction(InteractionInput::Select { uids: uids.clone() });

        (self.on_feature_selected)(uids);

        EventPropagation::Stop
    }
}

pub fn create_selection_handler<F>(
    dispatcher: DispatcherHandle,
    renderer: RendererHandle,
    on_feature_selected: F,
) -> SelectionHandler<F>
where
    F: Fn(Vec<String>) + Send + Sync + 'static,
{
    SelectionHandler::new(dispatcher, renderer, on_feature_selected)
}
