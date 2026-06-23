use crate::{
    dispatcher::Dispatcher,
    map::{controller::InteractionInput, query::FeatureQuery},
};
use galileo::{
    Map,
    control::{EventPropagation, UserEvent, UserEventHandler},
};

pub struct SelectionHandler<F>
where
    F: Fn(Vec<String>) + Send + Sync + 'static,
{
    dispatcher: Dispatcher,
    on_feature_selected: F,
}

impl<F> SelectionHandler<F>
where
    F: Fn(Vec<String>) + Send + Sync + 'static,
{
    pub fn new(dispatcher: Dispatcher, on_feature_selected: F) -> Self {
        Self {
            dispatcher,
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

        let uids = FeatureQuery::features_at_position(
            map,
            &self.dispatcher.controller().renderer,
            position,
        );
        let uids = uids.into_iter().map(|uid| uid.uid).collect::<Vec<_>>();

        if uids.is_empty() {
            self.dispatcher
                .handle()
                .dispatch_interaction(InteractionInput::ClearSelection);

            return EventPropagation::Propagate;
        }

        let selected = uids.clone();

        self.dispatcher
            .handle()
            .dispatch_interaction(InteractionInput::Select { uids });

        (self.on_feature_selected)(selected);

        EventPropagation::Stop
    }
}

pub fn create_selection_handler<F>(
    dispatcher: Dispatcher,
    on_feature_selected: F,
) -> SelectionHandler<F>
where
    F: Fn(Vec<String>) + Send + Sync + 'static,
{
    SelectionHandler::new(dispatcher, on_feature_selected)
}
