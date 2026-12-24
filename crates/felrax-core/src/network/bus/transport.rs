use super::{
    NetworkBus, OUTBOX_CAPACITY, PublishDisposition, PublishObserver, PublishPolicy,
    PublishUpdateKind, QueuedEnvelope, TRANSPORT_CAPACITY, TransportSink, TransportStatus,
};
use crate::{
    diagnostics::short_binary_id,
    felrax_message::{Envelope, envelope},
    group::GroupId,
    network::monitor::NetworkEventStatus,
    time::now_ts,
};
use crossbeam_channel::{Receiver, TrySendError, bounded};
use prost::Message as _;
use std::{collections::VecDeque, sync::Arc};
impl NetworkBus {
    pub fn register_transport(&self, transport_id: u64) -> Receiver<Vec<u8>> {
        self.register_transport_with_wake(transport_id, None)
    }

    /// Register a transport and optionally wake its consumer when bytes are queued.
    pub fn register_transport_with_wake(
        &self,
        transport_id: u64,
        wake: Option<Arc<dyn Fn() + Send + Sync>>,
    ) -> Receiver<Vec<u8>> {
        let (tx, rx) = bounded(TRANSPORT_CAPACITY);
        let transport = TransportSink {
            envelopes: tx,
            wake,
        };
        let mut state = self.inner.transports.lock();
        remove_expired(&mut state.outbox);
        while let Some(mut queued) = state.outbox.pop_front() {
            if queued.retry_at > now_ts().seconds.max(0) as u64 {
                state.outbox.push_front(queued);
                break;
            }
            match transport.try_send(queued.bytes) {
                Ok(()) => notify_dispatched(queued.tracking.take(), 1),
                Err(TrySendError::Full(bytes)) | Err(TrySendError::Disconnected(bytes)) => {
                    queued.bytes = bytes;
                    queued.attempts = queued.attempts.saturating_add(1);
                    queued.retry_at = retry_deadline(queued.attempts);
                    notify_retried(queued.tracking.as_ref(), queued.attempts);
                    state.outbox.push_front(queued);
                    break;
                }
            }
        }
        state.active.insert(transport_id, transport);
        rx
    }

    pub fn unregister_transport(&self, transport_id: u64) {
        self.inner.transports.lock().active.remove(&transport_id);
    }

    pub fn flush_transport(&self, transport_id: u64) {
        let mut state = self.inner.transports.lock();
        remove_expired(&mut state.outbox);
        let Some(transport) = state.active.get(&transport_id).cloned() else {
            return;
        };
        while let Some(mut queued) = state.outbox.pop_front() {
            if queued.retry_at > now_ts().seconds.max(0) as u64 {
                state.outbox.push_front(queued);
                break;
            }
            match transport.try_send(queued.bytes) {
                Ok(()) => notify_dispatched(queued.tracking.take(), 1),
                Err(TrySendError::Full(bytes)) => {
                    queued.bytes = bytes;
                    queued.attempts = queued.attempts.saturating_add(1);
                    queued.retry_at = retry_deadline(queued.attempts);
                    notify_retried(queued.tracking.as_ref(), queued.attempts);
                    state.outbox.push_front(queued);
                    break;
                }
                Err(TrySendError::Disconnected(bytes)) => {
                    queued.bytes = bytes;
                    queued.attempts = queued.attempts.saturating_add(1);
                    queued.retry_at = retry_deadline(queued.attempts);
                    notify_retried(queued.tracking.as_ref(), queued.attempts);
                    state.outbox.push_front(queued);
                    state.active.remove(&transport_id);
                    break;
                }
            }
        }
    }

    pub fn transport_status(&self) -> TransportStatus {
        let state = self.inner.transports.lock();
        TransportStatus {
            active_transports: state.active.len(),
            pending_envelopes: state.outbox.len(),
        }
    }

    pub fn send_envelope(&self, env: Envelope) -> PublishDisposition {
        self.send_envelope_with_policy(env, None, PublishPolicy::default())
    }

    pub fn send_envelope_tracked(
        &self,
        env: Envelope,
        tracking: Option<(PublishObserver, GroupId)>,
    ) -> PublishDisposition {
        self.send_envelope_with_policy(env, tracking, PublishPolicy::default())
    }

    pub fn send_envelope_with_policy(
        &self,
        env: Envelope,
        tracking: Option<(PublishObserver, GroupId)>,
        policy: PublishPolicy,
    ) -> PublishDisposition {
        log::trace!(
            "Core publishing message={} group={} body={}",
            short_binary_id(&env.transport_uid),
            short_binary_id(&env.group_id),
            body_kind(&env)
        );
        let bytes = match self.encode_envelope(&env) {
            Ok(bytes) => bytes,
            Err(err) => {
                log::error!(
                    "Failed to encode outbound message={}: {err}",
                    short_binary_id(&env.transport_uid)
                );
                notify_failed(tracking, format!("envelope encoding failed: {err}"));
                self.inner.monitor.record_outbound(
                    &env,
                    env.encoded_len(),
                    NetworkEventStatus::Failed,
                );
                return PublishDisposition::Failed;
            }
        };
        let queued = queued_envelope(bytes.clone(), tracking, policy);
        let mut state = self.inner.transports.lock();
        let mut delivered = 0;
        state
            .active
            .retain(|_, transport| match transport.try_send(bytes.clone()) {
                Ok(()) => {
                    delivered += 1;
                    true
                }
                Err(TrySendError::Full(_)) => true,
                Err(TrySendError::Disconnected(_)) => false,
            });
        // Success here means at least one local transport queue accepted bytes.
        // Full queues on other transports are not given separate retry entries,
        // and no remote acknowledgement has been observed at this point.
        let disposition = if delivered > 0 {
            notify_dispatched(queued.tracking, delivered);
            PublishDisposition::Delivered {
                transports: delivered,
            }
        } else {
            enqueue_smart(&mut state.outbox, queued)
        };
        drop(state);
        let status = match disposition {
            PublishDisposition::Delivered { transports } => {
                NetworkEventStatus::Delivered { transports }
            }
            PublishDisposition::Queued => NetworkEventStatus::Queued,
            PublishDisposition::Coalesced => NetworkEventStatus::Coalesced,
            PublishDisposition::Failed => NetworkEventStatus::Failed,
        };
        self.inner
            .monitor
            .record_outbound(&env, bytes.len(), status);
        disposition
    }
}

fn queued_envelope(
    bytes: Vec<u8>,
    tracking: Option<(PublishObserver, GroupId)>,
    policy: PublishPolicy,
) -> QueuedEnvelope {
    QueuedEnvelope {
        bytes,
        snapshot_key: policy.coalesce_key,
        expires_at: policy.expires_at,
        attempts: 0,
        retry_at: 0,
        tracking,
    }
}

fn retry_deadline(attempt: u32) -> u64 {
    let shift = attempt.saturating_sub(1).min(6);
    now_ts().seconds.max(0) as u64 + (1_u64 << shift)
}

fn enqueue_smart(
    outbox: &mut VecDeque<QueuedEnvelope>,
    mut queued: QueuedEnvelope,
) -> PublishDisposition {
    remove_expired(outbox);
    let now = now_ts().seconds.max(0) as u64;
    if queued.expires_at != 0 && queued.expires_at < now {
        notify_expired(
            queued.tracking.take(),
            "queued envelope already expired".to_owned(),
        );
        return PublishDisposition::Failed;
    }
    if let Some(key) = queued.snapshot_key.as_ref()
        && let Some(existing) = outbox
            .iter_mut()
            .find(|item| item.snapshot_key.as_ref() == Some(key))
    {
        notify_failed(
            existing.tracking.take(),
            "superseded by a newer snapshot".to_owned(),
        );
        *existing = queued;
        notify_queued(existing.tracking.as_ref());
        return PublishDisposition::Coalesced;
    }
    while outbox.len() >= OUTBOX_CAPACITY {
        if let Some(dropped) = outbox.pop_front() {
            notify_failed(dropped.tracking, "core outbox capacity exceeded".to_owned());
        }
    }
    outbox.push_back(queued);
    notify_queued(outbox.back().and_then(|item| item.tracking.as_ref()));
    PublishDisposition::Queued
}

fn remove_expired(outbox: &mut VecDeque<QueuedEnvelope>) {
    let now = now_ts().seconds.max(0) as u64;
    let mut retained = VecDeque::with_capacity(outbox.len());
    while let Some(item) = outbox.pop_front() {
        if item.expires_at == 0 || item.expires_at >= now {
            retained.push_back(item);
        } else {
            notify_expired(item.tracking, "queued envelope expired".to_owned());
        }
    }
    *outbox = retained;
}

fn notify_queued(tracking: Option<&(PublishObserver, GroupId)>) {
    if let Some((observer, group_id)) = tracking {
        observer.update(*group_id, PublishUpdateKind::Queued);
    }
}

fn notify_dispatched(tracking: Option<(PublishObserver, GroupId)>, transports: usize) {
    if let Some((observer, group_id)) = tracking {
        observer.update(group_id, PublishUpdateKind::Dispatched { transports });
    }
}

fn notify_retried(tracking: Option<&(PublishObserver, GroupId)>, attempt: u32) {
    if let Some((observer, group_id)) = tracking {
        observer.update(*group_id, PublishUpdateKind::Retried { attempt });
    }
}

fn notify_expired(tracking: Option<(PublishObserver, GroupId)>, reason: String) {
    if let Some((observer, group_id)) = tracking {
        observer.update(group_id, PublishUpdateKind::Expired { reason });
    }
}

fn notify_failed(tracking: Option<(PublishObserver, GroupId)>, reason: String) {
    if let Some((observer, group_id)) = tracking {
        observer.update(group_id, PublishUpdateKind::Failed { reason });
    }
}

pub(super) fn body_kind(env: &Envelope) -> &'static str {
    match env.body.as_ref() {
        Some(envelope::Body::Ack(_)) => "ack",
        Some(envelope::Body::ReplayStatus(_)) => "replay_status",
        Some(envelope::Body::Discovery(_)) => "discovery",
        Some(envelope::Body::StaticGroup(_)) => "static_group",
        Some(envelope::Body::Transport(_)) => "transport",
        None => "none",
    }
}

pub(super) fn queue_error_name<T>(error: &TrySendError<T>) -> &'static str {
    match error {
        TrySendError::Full(_) => "full",
        TrySendError::Disconnected(_) => "disconnected",
    }
}
