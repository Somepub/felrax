//! Event dispatch between runtime components for Felrax core.

use crate::{
    felrax_message::{Envelope, command::Cmd},
    group::GroupId,
    map::{
        CameraInput, ChatInput, ControllerResult, FeatureInput, GpsReceiver,
        GroupApplicationReceiver, InputEvent, InputReceiver, InteractionInput, MaintenanceInput,
        MapClickContext, MapController, MapError, MapStateHandle, RendererHandle,
        lat_lon_to_web_mercator,
    },
    network::{
        monitor::NetworkIngressSource,
        protocol_worker::{DecodedGroupApplication, OutboundObjectUpdate},
    },
    platform::location::{GpsLocation, LocationStatus},
    plugin::PluginCommand,
    profile::{ProfileHandle, TakServerContact},
    tak::{TakCotObject, TakCotParser, TakOutboundMessage},
};
use crate::{group, map};
use crossbeam_channel::{Receiver, Sender};
use galileo::Map;
use parking_lot::RwLock;
use std::{collections::VecDeque, sync::Arc};

type RuntimeWaker = Arc<RwLock<Option<Sender<()>>>>;

#[derive(Debug, Clone)]
pub enum DispatcherEvent {
    NetworkControl {
        envelope: Envelope,
        source: NetworkIngressSource,
    },
    GroupApplication(Box<DecodedGroupApplication>),
    ProfileChanged,
    OutboundCompleted(Vec<OutboundObjectUpdate>),
    PliCompleted {
        group_id: GroupId,
        success: bool,
    },
    TakConnected {
        server_id: String,
    },
    TakDisconnected {
        server_id: String,
    },
    Gps(GpsLocation),
    Heading(f64),
    LocationStatus(LocationStatus),
    Input(InputEvent),
}

type GpsForwarder = Arc<RwLock<Option<Sender<PluginCommand>>>>;

#[derive(Clone)]
pub struct DispatcherHandle {
    network_tx: Sender<DispatcherEvent>,
    pli_tx: Sender<DispatcherEvent>,
    interactive_tx: Sender<DispatcherEvent>,
    runtime_waker: RuntimeWaker,
    gps_forwarder: GpsForwarder,
}

impl DispatcherHandle {
    pub fn dispatch(&self, event: DispatcherEvent) -> bool {
        let event = match event {
            DispatcherEvent::Gps(gps) => match gps.sanitized() {
                Some(gps) => DispatcherEvent::Gps(gps),
                None => return false,
            },
            event => event,
        };
        self.dispatch_event(event, true)
    }

    pub fn dispatch_hosted_gps(&self, gps: GpsLocation) -> bool {
        let Some(gps) = gps.sanitized() else {
            return false;
        };
        self.dispatch_event(DispatcherEvent::Gps(gps), false)
    }

    fn dispatch_event(&self, event: DispatcherEvent, forward_gps: bool) -> bool {
        if forward_gps
            && let DispatcherEvent::Gps(gps) = &event
            && let Some(forwarder) = self.gps_forwarder.read().as_ref()
        {
            let _ = forwarder.send(PluginCommand::DispatchGps {
                location: gps.clone(),
            });
        }
        let sender = match &event {
            DispatcherEvent::GroupApplication(application)
                if application
                    .content
                    .command
                    .as_ref()
                    .and_then(|command| command.cmd.as_ref())
                    .is_some_and(|command| matches!(command, Cmd::UpdatePli(_))) =>
            {
                &self.pli_tx
            }
            DispatcherEvent::NetworkControl { .. }
            | DispatcherEvent::GroupApplication(_)
            | DispatcherEvent::ProfileChanged
            | DispatcherEvent::OutboundCompleted(_)
            | DispatcherEvent::PliCompleted { .. }
            | DispatcherEvent::TakConnected { .. }
            | DispatcherEvent::TakDisconnected { .. } => &self.network_tx,
            DispatcherEvent::Gps(_)
            | DispatcherEvent::Heading(_)
            | DispatcherEvent::LocationStatus(_)
            | DispatcherEvent::Input(_) => &self.interactive_tx,
        };
        let accepted = sender.send(event).is_ok();
        if accepted {
            self.wake_runtime();
        }
        accepted
    }

    pub fn dispatch_gps(&self, gps: GpsLocation) -> bool {
        self.dispatch(DispatcherEvent::Gps(gps))
    }

    pub fn dispatch_heading(&self, heading_deg: f64) -> bool {
        if !heading_deg.is_finite() {
            return false;
        }
        self.dispatch(DispatcherEvent::Heading(heading_deg.rem_euclid(360.0)))
    }

    pub fn dispatch_feature(&self, feature_input: FeatureInput) -> bool {
        self.dispatch(DispatcherEvent::Input(InputEvent::Feature(feature_input)))
    }

    pub fn dispatch_tak_cot(&self, xml: &str, received_at: u64) -> Result<usize, String> {
        self.dispatch_tak_cot_with_contacts(xml, received_at, &[])
    }

    pub fn dispatch_tak_cot_with_contacts(
        &self,
        xml: &str,
        received_at: u64,
        contacts: &[TakServerContact],
    ) -> Result<usize, String> {
        self.dispatch_tak_cot_from_server("", xml, received_at, contacts)
    }

    pub fn dispatch_tak_cot_from_server(
        &self,
        server_id: &str,
        xml: &str,
        received_at: u64,
        contacts: &[TakServerContact],
    ) -> Result<usize, String> {
        let objects = TakCotParser::new()
            .parse_events_with_contacts(xml, received_at, contacts)
            .map_err(|error| error.to_string())?;
        let mut accepted = 0;
        for object in objects {
            let was_accepted = match object {
                TakCotObject::Upsert(mut info) => {
                    if !server_id.is_empty()
                        && !info.tak_server_ids.iter().any(|id| id == server_id)
                    {
                        info.tak_server_ids.push(server_id.to_owned());
                    }
                    self.dispatch_feature(FeatureInput::MirrorUpsert { info })
                }
                TakCotObject::Remove(uid) => {
                    self.dispatch_feature(FeatureInput::MirrorRemove { uid })
                }
                TakCotObject::Chat(chat) => self.dispatch_chat(ChatInput::ReceiveTakMessage {
                    server_id: server_id.to_owned(),
                    sender_uid: chat.sender_uid.clone(),
                    sender_name: chat.sender_callsign.clone(),
                    recipient_uid: chat.recipient_uid,
                    chatroom: chat.chatroom,
                    group_uid: chat.group_uid,
                    participants: chat
                        .participant_uids
                        .into_iter()
                        .map(|uid| {
                            let name = contacts
                                .iter()
                                .find(|c| c.uid == uid)
                                .map(|c| c.callsign.clone())
                                .or_else(|| {
                                    chat.room_event
                                        .hierarchy
                                        .get(&uid)
                                        .filter(|s| !s.is_empty())
                                        .cloned()
                                })
                                .or_else(|| {
                                    (uid == chat.sender_uid).then(|| chat.sender_callsign.clone())
                                })
                                .unwrap_or_default();
                            (uid, name)
                        })
                        .collect(),
                    room_event: chat.room_event,
                    message: map::ChatMessage {
                        uid: chat.message_uid,
                        text: chat.text,
                        ts: chat.timestamp,
                        from_self: false,
                        sender_uid: chat.sender_uid,
                        sender_name: chat.sender_callsign,
                    },
                }),
                TakCotObject::Ignore => false,
            };
            if was_accepted {
                accepted += 1;
            }
        }
        Ok(accepted)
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
    pli_rx: Receiver<DispatcherEvent>,
    interactive_rx: Receiver<DispatcherEvent>,
    pending: VecDeque<DispatcherEvent>,
    profile_identity_refresh_pending: bool,
    controller: MapController,
}

impl Dispatcher {
    pub fn new(controller: MapController) -> Self {
        let (network_tx, network_rx) = crossbeam_channel::bounded(8_192);
        let (pli_tx, pli_rx) = crossbeam_channel::bounded(8_192);
        let (interactive_tx, interactive_rx) = crossbeam_channel::unbounded();

        let runtime_waker: RuntimeWaker = Arc::new(RwLock::new(None));

        Self {
            handle: DispatcherHandle {
                network_tx,
                pli_tx,
                interactive_tx,
                runtime_waker,
                gps_forwarder: Arc::new(RwLock::new(None)),
            },
            network_rx,
            pli_rx,
            interactive_rx,
            pending: VecDeque::new(),
            profile_identity_refresh_pending: false,
            controller,
        }
    }

    pub fn initialize(&mut self, map: &mut Map) -> Result<(), MapError> {
        self.controller.initialize(map)
    }

    pub fn handle(&self) -> DispatcherHandle {
        self.handle.clone()
    }

    pub fn set_runtime_waker(&self, wake_tx: Sender<()>) {
        self.handle.set_runtime_waker(wake_tx.clone());
        self.controller.set_local_map_runtime_waker(wake_tx);
    }

    pub fn controller(&self) -> &MapController {
        &self.controller
    }

    pub fn controller_mut(&mut self) -> &mut MapController {
        &mut self.controller
    }

    pub fn set_feature_forwarder(&mut self, forwarder: Sender<FeatureInput>) {
        self.controller.set_feature_forwarder(forwarder);
    }

    pub fn set_tak_forwarder(&mut self, forwarder: Sender<TakOutboundMessage>) {
        self.controller.set_tak_forwarder(forwarder);
    }

    pub fn set_gps_forwarder(&mut self, forwarder: Sender<PluginCommand>) {
        *self.handle.gps_forwarder.write() = Some(forwarder);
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
        !self.pending.is_empty()
            || !self.interactive_rx.is_empty()
            || !self.pli_rx.is_empty()
            || !self.network_rx.is_empty()
            || self.profile_identity_refresh_pending
    }

    pub fn has_interactive_queued(&self) -> bool {
        !self.pending.is_empty() || !self.interactive_rx.is_empty()
    }

    pub fn queued_len(&self) -> usize {
        self.pending.len()
            + self.interactive_rx.len()
            + self.pli_rx.len()
            + self.network_rx.len()
            + usize::from(self.profile_identity_refresh_pending)
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn profile_identity_refresh_pending(&self) -> bool {
        self.profile_identity_refresh_pending
    }

    pub fn has_local_restore(&self) -> bool {
        self.controller.has_local_restore()
    }

    pub fn has_pending_display_scale_refresh(&self) -> bool {
        self.controller.has_pending_display_scale_refresh()
    }

    pub fn render_display_scale_refresh_step(
        &mut self,
        map: &mut Map,
        limit: usize,
    ) -> Result<ControllerResult, MapError> {
        self.controller
            .render_display_scale_refresh_step(map, limit)
    }

    pub fn has_location(&self) -> bool {
        let Some(state) = self.controller.map_state.try_read() else {
            return false;
        };
        let has_location = state
            .current_gps
            .try_read()
            .is_some_and(|location| location.is_some());
        has_location && !state.is_current_gps_cached()
    }

    pub fn poll_local_restore(&mut self) -> bool {
        self.controller.poll_local_restore()
    }

    pub fn flush_local_store(&self) {
        self.controller.flush_local_store();
    }

    pub fn local_restore_remaining(&self) -> usize {
        self.controller.local_restore_remaining()
    }

    pub fn local_restore_total(&self) -> usize {
        self.controller.local_restore_total()
    }

    pub(crate) fn take_local_restore_events(&mut self) -> Vec<map::RestoredMapObject> {
        self.controller.take_local_restore_events()
    }

    pub(crate) fn take_local_restore_watermarks(&mut self) -> Vec<(group::GroupId, String, u64)> {
        self.controller.take_local_restore_watermarks()
    }

    pub fn local_persistence_snapshot(&self) -> map::LocalPersistenceSnapshot {
        self.controller.local_persistence_snapshot()
    }

    pub(crate) fn persist_replay_checkpoints(&self, checkpoints: Vec<(String, Vec<u8>)>) {
        self.controller.persist_replay_checkpoints(checkpoints);
    }

    pub fn flush_deferred_network(&mut self) -> usize {
        self.controller.flush_deferred_network()
    }

    pub fn pli_send_due(&self) -> bool {
        self.controller.pli_send_due()
    }

    pub fn flush_pending_pli(&mut self) -> usize {
        self.controller.flush_pending_pli()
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
        let mut user_interaction_processed = false;

        for _ in 0..limit {
            let Some((event, coalescable)) = self.next_event() else {
                break;
            };
            let event = if coalescable {
                self.coalesce_location(event)
            } else {
                event
            };
            let event = match event {
                DispatcherEvent::Input(InputEvent::Interaction(
                    request @ InteractionInput::HitTestAndSelect { .. },
                )) => match self.try_resolve_hit_test(map, request) {
                    Ok(interaction) => DispatcherEvent::Input(InputEvent::Interaction(interaction)),
                    Err(request) => {
                        self.pending
                            .push_front(DispatcherEvent::Input(InputEvent::Interaction(*request)));
                        break;
                    }
                },
                event => event,
            };
            user_interaction_processed |=
                matches!(&event, DispatcherEvent::Input(InputEvent::Interaction(_)));
            let kind = match &event {
                DispatcherEvent::GroupApplication(application) => match application
                    .content
                    .command
                    .as_ref()
                    .and_then(|command| command.cmd.as_ref())
                {
                    Some(Cmd::AddFeature(_)) => "group/add-feature",
                    Some(Cmd::UpdateFeature(_)) => "group/update-feature",
                    Some(Cmd::UpdateStream(_)) => "camera/stream",
                    Some(Cmd::UpdatePli(_)) => "pli",
                    Some(Cmd::RemoveFeatures(_)) => "group/remove-features",
                    Some(Cmd::MoveFeature(_)) => "group/move-feature",
                    Some(Cmd::SendChatMessage(_)) => "chat",
                    Some(Cmd::SendPicture(_)) => "picture",
                    Some(Cmd::PublishCameraSignal(_)) => "camera/signal",
                    Some(Cmd::AddTask(_)) => "group/task/add",
                    Some(Cmd::UpdateTask(_)) => "group/task/update",
                    Some(Cmd::RemoveTask(_)) => "group/task/remove",
                    Some(Cmd::UnshareTask(_)) => "group/task/unshare",
                    Some(Cmd::SetGroupMemberRole(_)) => "group/member-role",
                    None => "group/empty-command",
                },
                DispatcherEvent::Input(InputEvent::Maintenance(
                    MaintenanceInput::RefreshDisplayScale,
                )) => "refresh-display-scale",
                DispatcherEvent::Input(_) => "input",
                DispatcherEvent::NetworkControl { .. } => "network-control",
                _ => "runtime-event",
            };
            let event_started = web_time::Instant::now();
            let current = self.process(map, event)?;
            let elapsed = event_started.elapsed();
            if elapsed >= web_time::Duration::from_millis(150) {
                log::warn!(
                    "Slow dispatcher event kind={kind} elapsed_ms={}",
                    elapsed.as_millis()
                );
            }
            result.merge(current);
            if started.elapsed() >= max_duration {
                break;
            }
        }

        if self.profile_identity_refresh_pending
            && !user_interaction_processed
            && !self.has_interactive_queued()
            && let Some(refresh) = self.controller.refresh_profile_identity()
        {
            self.profile_identity_refresh_pending =
                self.controller.has_pending_profile_identity_refresh();
            result.merge(refresh);
        }

        Ok(result)
    }

    fn next_event(&mut self) -> Option<(DispatcherEvent, bool)> {
        if let Some(event) = self.pending.pop_front() {
            return Some((event, false));
        }
        self.interactive_rx
            .try_recv()
            .ok()
            .map(|event| (event, true))
            .or_else(|| self.pli_rx.try_recv().ok().map(|event| (event, false)))
            .or_else(|| self.network_rx.try_recv().ok().map(|event| (event, false)))
    }

    fn coalesce_location(&mut self, event: DispatcherEvent) -> DispatcherEvent {
        match event {
            DispatcherEvent::Gps(mut latest) => {
                while let Ok(next) = self.interactive_rx.try_recv() {
                    match next {
                        DispatcherEvent::Gps(gps) => latest = gps,
                        other => {
                            self.pending.push_front(other);
                            break;
                        }
                    }
                }
                DispatcherEvent::Gps(latest)
            }
            DispatcherEvent::Heading(mut latest) => {
                while let Ok(next) = self.interactive_rx.try_recv() {
                    match next {
                        DispatcherEvent::Heading(heading) => latest = heading,
                        other => {
                            self.pending.push_front(other);
                            break;
                        }
                    }
                }
                DispatcherEvent::Heading(latest)
            }
            other => other,
        }
    }

    pub fn tick_pli(&mut self, map: &mut Map) -> Result<ControllerResult, MapError> {
        self.controller.tick_pli(map)
    }

    pub fn tick_location(&mut self, map: &mut Map) -> Result<ControllerResult, MapError> {
        self.controller.tick_location(map)
    }

    pub fn process(
        &mut self,
        map: &mut Map,
        event: DispatcherEvent,
    ) -> Result<ControllerResult, MapError> {
        match event {
            DispatcherEvent::Gps(gps) => self.controller.receive_gps(map, gps),
            DispatcherEvent::Heading(heading_deg) => {
                self.controller.receive_heading(map, heading_deg)
            }
            DispatcherEvent::LocationStatus(status) => {
                *self.controller.map_state.read().location_status.write() = status;
                Ok(ControllerResult {
                    map_changed: false,
                    ui_changed: true,
                })
            }
            DispatcherEvent::NetworkControl { envelope, source } => {
                self.controller.receive_network_control(envelope, source)
            }
            DispatcherEvent::GroupApplication(application) => {
                self.controller.receive_group_application(map, *application)
            }
            DispatcherEvent::ProfileChanged => {
                self.controller.request_profile_identity_refresh();
                self.profile_identity_refresh_pending = true;
                Ok(ControllerResult::unchanged())
            }
            DispatcherEvent::OutboundCompleted(updates) => {
                Ok(self.controller.observe_outbound_completed(&updates))
            }
            DispatcherEvent::PliCompleted { group_id, success } => {
                Ok(self.controller.observe_pli_completed(group_id, success))
            }
            DispatcherEvent::TakConnected { server_id } => {
                Ok(self.controller.on_tak_server_connected(&server_id))
            }
            DispatcherEvent::TakDisconnected { server_id } => {
                self.controller.on_tak_server_disconnected(&server_id);
                Ok(ControllerResult::unchanged())
            }
            DispatcherEvent::Input(InputEvent::Interaction(
                request @ InteractionInput::HitTestAndSelect { .. },
            )) => match self.try_resolve_hit_test(map, request) {
                Ok(interaction) => self
                    .controller
                    .receive_input(map, InputEvent::Interaction(interaction)),
                Err(request) => {
                    self.pending
                        .push_front(DispatcherEvent::Input(InputEvent::Interaction(*request)));
                    self.handle.wake_runtime();
                    Ok(ControllerResult::unchanged())
                }
            },
            DispatcherEvent::Input(input) => self.controller.receive_input(map, input),
        }
    }

    fn try_resolve_hit_test(
        &self,
        map: &mut Map,
        request: InteractionInput,
    ) -> Result<InteractionInput, Box<InteractionInput>> {
        let (
            screen_position,
            coordinates,
            self_uid,
            enqueued_at,
            empty_click_context,
            add_menu_on_empty,
        ) = match &request {
            InteractionInput::HitTestAndSelect {
                screen_position,
                coordinates,
                self_uid,
                enqueued_at,
                empty_click_context,
                add_menu_on_empty,
            } => (
                *screen_position,
                *coordinates,
                self_uid.as_str(),
                *enqueued_at,
                empty_click_context,
                *add_menu_on_empty,
            ),
            _ => return Ok(request),
        };
        let Some(renderer) = self.controller.renderer.try_read() else {
            return Err(Box::new(request));
        };
        let queue_delay = enqueued_at.elapsed();
        if queue_delay >= web_time::Duration::from_millis(50) {
            log::warn!(
                "Map selection waited in runtime queue for {}ms",
                queue_delay.as_millis()
            );
        }
        let hit_test_started = web_time::Instant::now();
        let hit_position = coordinates
            .and_then(|(latitude, longitude)| {
                map.view()
                    .map_to_screen(lat_lon_to_web_mercator(latitude, longitude))
            })
            .unwrap_or(screen_position);
        let uids = renderer.features_at_screen_position(map, hit_position, self_uid);
        let hit_test_elapsed = hit_test_started.elapsed();
        if hit_test_elapsed >= web_time::Duration::from_millis(20) {
            log::warn!(
                "Slow map selection hit-test hits={} elapsed_ms={}",
                uids.len(),
                hit_test_elapsed.as_millis()
            );
        }
        drop(renderer);
        if uids.is_empty() {
            log::debug!("Deferred map selection hit-test found no objects");
            let context = empty_click_context.map(|context| MapClickContext {
                screen_position: hit_position,
                ..context
            });
            return Ok(match (add_menu_on_empty, context) {
                (true, Some(context)) => InteractionInput::OpenAddMenu { context },
                (_, context) => InteractionInput::ClearSelectionFromMap { context },
            });
        }
        log::debug!(
            "Deferred map selection hit-test found {} object(s)",
            uids.len()
        );
        Ok(InteractionInput::Select {
            uids,
            screen_position: hit_position,
            coordinates,
        })
    }

    pub fn process_network_control(
        &mut self,
        envelope: Envelope,
    ) -> Result<ControllerResult, MapError> {
        self.controller
            .receive_network_control(envelope, NetworkIngressSource::Stream)
    }
}

#[cfg(test)]
impl DispatcherHandle {
    pub(crate) fn recording() -> (Self, Receiver<DispatcherEvent>) {
        let (tx, rx) = crossbeam_channel::unbounded();
        (
            Self {
                network_tx: tx.clone(),
                pli_tx: tx.clone(),
                interactive_tx: tx,
                runtime_waker: Arc::new(RwLock::new(None)),
                gps_forwarder: Arc::new(RwLock::new(None)),
            },
            rx,
        )
    }
}
