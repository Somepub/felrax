use galileo::{
    Map,
    control::{EventPropagation, UserEvent, UserEventHandler},
};

use crate::map::{
    controller::InputEvent,
    dispatcher::{DispatcherEvent, MapDispatcher},
};

pub struct SelectionHandler<F>
where
    F: Fn(String) + Send + Sync + 'static,
{
    dispatcher: MapDispatcher,
    on_feature_selected: F,
}

impl<F> SelectionHandler<F>
where
    F: Fn(String) + Send + Sync + 'static,
{
    pub fn new(dispatcher: MapDispatcher, on_feature_selected: F) -> Self {
        Self {
            dispatcher,
            on_feature_selected,
        }
    }
}

impl<F> UserEventHandler for SelectionHandler<F>
where
    F: Fn(String) + Send + Sync + 'static,
{
    fn handle(&self, event: &UserEvent, map: &mut Map) -> EventPropagation {
        let UserEvent::Click(_, click) = event else {
            return EventPropagation::Propagate;
        };

        let Some(position) = map.view().screen_to_map(click.screen_pointer_position) else {
            return EventPropagation::Stop;
        };

        let Some(uid) = self
            .dispatcher
            .controller()
            .renderer
            .feature_at_position(map, position)
        else {
            self.dispatcher
                .dispatch(DispatcherEvent::Input(InputEvent::ClearSelection));

            return EventPropagation::Propagate;
        };

        self.dispatcher
            .dispatch(DispatcherEvent::Input(InputEvent::SelectFeature {
                uid: uid.clone(),
            }));

        (self.on_feature_selected)(uid);

        EventPropagation::Stop
    }
}

pub fn create_selection_handler<F>(
    dispatcher: MapDispatcher,
    on_feature_selected: F,
) -> SelectionHandler<F>
where
    F: Fn(String) + Send + Sync + 'static,
{
    SelectionHandler::new(dispatcher, on_feature_selected)
}
