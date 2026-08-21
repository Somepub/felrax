use crate::{
    diagnostics::short_binary_id,
    felrax_message::{Envelope, MlsMessageKind, envelope},
    map::{
        CameraInput, ChatInput, ControllerResult, FeatureInput, GpsReceiver, InputEvent,
        InputReceiver, InteractionInput, MaintenanceInput, MapController, MapError, MapStateHandle,
        NetworkReceiver, RendererHandle,
    },
    platform::gps::{GpsLocation, GpsOrigin},
    profile::ProfileHandle,
};
use crossbeam_channel::{Receiver, Sender};
use galileo::Map;
use parking_lot::RwLock;
use std::sync::Arc;

type RuntimeWaker = Arc<RwLock<Option<Sender<()>>>>;

#[derive(Debug, Clone)]
pub enum DispatcherEvent {
    Network(Envelope),
    Gps(GpsLocation),
    Input(InputEvent),
}

#[derive(Clone)]
pub struct DispatcherHandle {
    network_tx: Sender<DispatcherEvent>,
    interactive_tx: Sender<DispatcherEvent>,
    priority_tx: Sender<DispatcherEvent>,
    runtime_waker: RuntimeWaker,
}

impl DispatcherHandle {
    pub fn dispatch(&self, event: DispatcherEvent) -> bool {
        let sender = match &event {
            DispatcherEvent::Network(Envelope {
                body: Some(envelope::Body::Discovery(_)),
                ..
            }) => &self.priority_tx,
            DispatcherEvent::Network(Envelope {
                body: Some(envelope::Body::Mls(payload)),
                ..
            }) if matches!(
                MlsMessageKind::try_from(payload.kind).ok(),
                Some(MlsMessageKind::MlsCommit | MlsMessageKind::MlsWelcome)
            ) =>
            {
                &self.priority_tx
            }
            DispatcherEvent::Network(_) => &self.network_tx,
            DispatcherEvent::Gps(_) | DispatcherEvent::Input(_) => &self.interactive_tx,
        };
        let accepted = sender.send(event).is_ok();
        if accepted {
            self.wake_runtime();
        }
        accepted
    }

    pub fn dispatch_network(&self, envelope: Envelope) -> bool {
        log::trace!(
            "DISPATCH network uid={}",
            short_binary_id(&envelope.transport_uid)
        );
        self.dispatch(DispatcherEvent::Network(envelope))
    }

    pub fn dispatch_gps(&self, gps: GpsLocation) -> bool {
        self.dispatch(DispatcherEvent::Gps(gps))
    }

    pub fn dispatch_feature(&self, feature_input: FeatureInput) -> bool {
        self.dispatch(DispatcherEvent::Input(InputEvent::Feature(feature_input)))
    }

    pub fn dispatch_interaction(&self, interaction_input: InteractionInput) -> bool {
        self.dispatch(DispatcherEvent::Input(InputEvent::Interaction(
            interaction_input,
        )))
    }

    pub fn dispatch_chat(&self, chat_input: ChatInput) -> bool {
        self.dispatch(DispatcherEvent::Input(InputEvent::Chat(chat_input)))
    }

    pub fn dispatch_camera(&self, camera_input: CameraInput) -> bool {
        self.dispatch(DispatcherEvent::Input(InputEvent::Camera(camera_input)))
    }

    pub fn dispatch_maintenance(&self, maintenance_input: MaintenanceInput) -> bool {
        self.dispatch(DispatcherEvent::Input(InputEvent::Maintenance(
            maintenance_input,
        )))
    }

    pub fn set_runtime_waker(&self, wake_tx: Sender<()>) {
        *self.runtime_waker.write() = Some(wake_tx);
    }

    pub fn clear_runtime_waker(&self) {
        *self.runtime_waker.write() = None;
    }

    fn wake_runtime(&self) {
        if let Some(wake_tx) = self.runtime_waker.read().as_ref() {
            let _ = wake_tx.try_send(());
        }
    }
}

pub struct Dispatcher {
    handle: DispatcherHandle,
    network_rx: Receiver<DispatcherEvent>,
    interactive_rx: Receiver<DispatcherEvent>,
    priority_rx: Receiver<DispatcherEvent>,
    controller: MapController,
}

impl Dispatcher {
    pub fn new(controller: MapController) -> Self {
        let (network_tx, network_rx) = crossbeam_channel::bounded(8_192);
        let (interactive_tx, interactive_rx) = crossbeam_channel::unbounded();
        let (priority_tx, priority_rx) = crossbeam_channel::bounded(1_024);

        let runtime_waker: RuntimeWaker = Arc::new(RwLock::new(None));

        Self {
            handle: DispatcherHandle {
                network_tx,
                interactive_tx,
                priority_tx,
                runtime_waker,
            },
            network_rx,
            interactive_rx,
            priority_rx,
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

    pub fn map_state(&self) -> MapStateHandle {
        self.controller.map_state.clone()
    }

    pub fn profile(&self) -> ProfileHandle {
        self.controller.profile.clone()
    }

    pub fn renderer(&self) -> RendererHandle {
        self.controller.renderer.clone()
    }

    pub fn has_queued(&self) -> bool {
        !self.priority_rx.is_empty()
            || !self.interactive_rx.is_empty()
            || !self.network_rx.is_empty()
    }

    pub fn has_local_restore(&self) -> bool {
        self.controller.has_local_restore()
    }

    pub fn has_manual_location(&self) -> bool {
        self.controller
            .map_state
            .read()
            .current_gps
            .read()
            .as_ref()
            .is_some_and(|gps| gps.origin == GpsOrigin::Manual)
    }

    pub fn poll_local_restore(&mut self) {
        self.controller.poll_local_restore();
    }

    pub fn local_restore_remaining(&self) -> usize {
        self.controller.local_restore_remaining()
    }

    pub fn flush_deferred_network(&mut self) -> usize {
        self.controller.flush_deferred_network()
    }

    pub fn restore_local_page(
        &mut self,
        map: &mut Map,
        limit: usize,
        max_duration: web_time::Duration,
    ) -> Result<ControllerResult, MapError> {
        self.controller.restore_local_page(map, limit, max_duration)
    }

    pub fn process_queued(
        &mut self,
        map: &mut Map,
        limit: usize,
        max_duration: web_time::Duration,
    ) -> Result<ControllerResult, MapError> {
        let mut result = ControllerResult::unchanged();
        let started = web_time::Instant::now();

        for _ in 0..limit {
            let event = self
                .priority_rx
                .try_recv()
                .or_else(|_| self.interactive_rx.try_recv())
                .or_else(|_| self.network_rx.try_recv());
            let Ok(event) = event else {
                break;
            };
            let current = self.process(map, event)?;
            result.merge(current);
            if started.elapsed() >= max_duration {
                break;
            }
        }

        Ok(result)
    }

    pub fn tick_pli(&mut self, map: &mut Map) -> Result<ControllerResult, MapError> {
        self.controller.tick_pli(map)
    }

    pub fn tick_manual_location(&mut self, map: &mut Map) -> Result<ControllerResult, MapError> {
        self.controller.tick_manual_location(map)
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
