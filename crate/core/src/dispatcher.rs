use crate::{
    felrax_message::Envelope,
    map::{
        MapError,
        controller::{
            CameraInput, ChatInput, ControllerResult, FeatureInput, GpsReceiver, InputEvent,
            InputReceiver, InteractionInput, MapController, NetworkReceiver,
        },
        renderer::RendererHandle,
        state::MapStateHandle,
    },
    platform::gps::GpsLocation,
    profile::ProfileHandle,
};
use galileo::Map;
use std::sync::mpsc::{self, Receiver, Sender};

#[derive(Debug, Clone)]
pub enum DispatcherEvent {
    Network(Envelope),
    Gps(GpsLocation),
    Input(InputEvent),
}

#[derive(Clone)]
pub struct DispatcherHandle {
    tx: Sender<DispatcherEvent>,
}

impl DispatcherHandle {
    pub fn dispatch(&self, event: DispatcherEvent) {
        let _ = self.tx.send(event);
    }

    pub fn dispatch_feature(&self, feature_input: FeatureInput) {
        self.dispatch(DispatcherEvent::Input(InputEvent::Feature(feature_input)));
    }

    pub fn dispatch_interaction(&self, interaction_input: InteractionInput) {
        self.dispatch(DispatcherEvent::Input(InputEvent::Interaction(
            interaction_input,
        )));
    }

    pub fn dispatch_chat(&self, chat_input: ChatInput) {
        self.dispatch(DispatcherEvent::Input(InputEvent::Chat(chat_input)));
    }

    pub fn dispatch_camera(&self, camera_input: CameraInput) {
        self.dispatch(DispatcherEvent::Input(InputEvent::Camera(camera_input)));
    }
}

pub struct Dispatcher {
    handle: DispatcherHandle,
    rx: Receiver<DispatcherEvent>,
    controller: MapController,
}

impl Dispatcher {
    pub fn new(controller: MapController) -> Self {
        let (tx, rx) = mpsc::channel();

        Self {
            handle: DispatcherHandle { tx },
            rx,
            controller,
        }
    }

    pub fn initialize(&mut self, map: &mut Map) -> Result<(), MapError> {
        self.controller.initialize(map)
    }

    pub fn handle(&self) -> DispatcherHandle {
        self.handle.clone()
    }

    pub fn controller(&self) -> &MapController {
        &self.controller
    }

    pub fn controller_mut(&mut self) -> &mut MapController {
        &mut self.controller
    }

    pub fn map_state(&self) -> &MapStateHandle {
        &self.controller.map_state
    }

    pub fn profile(&self) -> &ProfileHandle {
        &self.controller.profile
    }

    pub fn renderer(&self) -> &RendererHandle {
        &self.controller.renderer
    }

    pub fn process_queued(&mut self, map: &mut Map) -> Result<ControllerResult, MapError> {
        let mut result = ControllerResult::unchanged();

        while let Ok(event) = self.rx.try_recv() {
            let current = self.process(map, event)?;

            result.merge(current);
        }

        Ok(result)
    }

    pub fn process(
        &mut self,
        map: &mut Map,
        event: DispatcherEvent,
    ) -> Result<ControllerResult, MapError> {
        match event {
            DispatcherEvent::Gps(gps) => self.controller.receive_gps(map, gps),
            DispatcherEvent::Network(env) => self.controller.receive_network(map, env),
            DispatcherEvent::Input(input) => self.controller.receive_input(map, input),
        }
    }
}
