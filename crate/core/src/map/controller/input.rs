use crate::{
    felrax_message::{
        Envelope, Event, Feature, FeatureAdded, FeatureRemoved, envelope::Body, event::Ev,
    },
    map::controller::{ControllerResult, FeatureReceiver as _, MapController},
    plugin::PluginError,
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
    Select { uid: String },
    ClearSelection,
}

pub trait InputReceiver {
    fn receive_input(
        &mut self,
        map: &mut Map,
        event: InputEvent,
    ) -> Result<ControllerResult, PluginError>;
}

impl InputReceiver for MapController {
    fn receive_input(
        &mut self,
        map: &mut Map,
        event: InputEvent,
    ) -> Result<ControllerResult, PluginError> {
        match event {
            InputEvent::AddFeature { feature } => self.add_feature(map, feature),

            InputEvent::RemoveFeature { uid } => self.delete_feature(map, uid),

            InputEvent::SelectFeature { uid } => {
                self.overlay.write().selection_items.write().clear();

                Ok(ControllerResult {
                    map_changed: false,
                    ui_changed: true,
                })
            }

            InputEvent::ClearSelection => {
                self.overlay.write().selection_items.write().clear();

                Ok(ControllerResult {
                    map_changed: false,
                    ui_changed: true,
                })
            }
        }
    }
}

impl MapController {
    fn add_feature(
        &mut self,
        map: &mut Map,
        feature: Feature,
    ) -> Result<ControllerResult, PluginError> {
        let result = self.receive_feature(map, feature.clone(), true)?;

        let env = Envelope {
            sender_uid: self.device.uid.clone(),
            body: Some(Body::Event(Event {
                ev: Some(Ev::FeatureAdded(FeatureAdded {
                    feature: Some(feature),
                })),
            })),
            ..Default::default()
        };

        self.publish_envelope(env)?;

        Ok(result)
    }

    fn delete_feature(
        &mut self,
        map: &mut Map,
        uid: String,
    ) -> Result<ControllerResult, PluginError> {
        let result = self.remove_feature(map, uid.clone(), true)?;

        let env = Envelope {
            sender_uid: self.device.uid.clone(),

            body: Some(Body::Event(Event {
                ev: Some(Ev::FeatureRemoved(FeatureRemoved { uid })),
            })),

            ..Default::default()
        };

        self.publish_envelope(env)?;

        Ok(result)
    }
}
