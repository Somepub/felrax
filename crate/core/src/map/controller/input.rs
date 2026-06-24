use crate::{
    felrax_message::Feature,
    map::{
        MapError,
        controller::{ControllerResult, FeatureReceiver as _, MapController},
    },
};
use galileo::Map;

#[derive(Debug, Clone)]
pub enum InputEvent {
    Feature(FeatureInput),
    Interaction(InteractionInput),
}

#[derive(Debug, Clone)]
pub enum FeatureInput {
    Add { feature: Feature },
    Remove { uid: String },
}

#[derive(Debug, Clone)]
pub enum InteractionInput {
    Select { uids: Vec<String> },
    ClearSelection,
}

pub trait InputReceiver {
    fn receive_input(
        &mut self,
        map: &mut Map,
        event: InputEvent,
    ) -> Result<ControllerResult, MapError>;
}

impl InputReceiver for MapController {
    fn receive_input(
        &mut self,
        map: &mut Map,
        event: InputEvent,
    ) -> Result<ControllerResult, MapError> {
        match event {
            InputEvent::Feature(feature) => self.handle_feature(map, feature),
            InputEvent::Interaction(interaction) => self.handle_interaction(interaction),
        }
    }
}

impl MapController {
    fn add_feature(
        &mut self,
        map: &mut Map,
        feature: Feature,
    ) -> Result<ControllerResult, MapError> {
        self.broadcast_feature_added(feature.clone());

        let result = self.receive_feature(map, feature, true)?;

        Ok(result)
    }

    fn delete_feature(&mut self, map: &mut Map, uid: String) -> Result<ControllerResult, MapError> {
        self.broadcast_feature_removed(uid.clone());

        let result = self.remove_feature(map, uid, true)?;

        Ok(result)
    }

    fn handle_feature(
        &mut self,
        map: &mut Map,
        event: FeatureInput,
    ) -> Result<ControllerResult, MapError> {
        match event {
            FeatureInput::Add { feature } => self.add_feature(map, feature),
            FeatureInput::Remove { uid } => self.delete_feature(map, uid),
        }
    }

    fn handle_interaction(
        &mut self,
        event: InteractionInput,
    ) -> Result<ControllerResult, MapError> {
        match event {
            InteractionInput::Select { uids } => {
                *self.map_state.write().selected_features.write() = uids;

                Ok(ControllerResult {
                    map_changed: false,
                    ui_changed: true,
                })
            }

            InteractionInput::ClearSelection => {
                self.map_state.write().selected_features.write().clear();

                Ok(ControllerResult {
                    map_changed: false,
                    ui_changed: true,
                })
            }
        }
    }
}
