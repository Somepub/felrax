use super::{
    inbound::classify, inbound_independent::Predecoded, independent::decode_group_application,
};
use crate::{
    felrax_message::{Envelope, envelope::Body},
    group::decode_group_id,
    network::monitor::NetworkIngressSource,
    profile::{LocalProfile, wire_device_id_from_public_key},
};
use std::{iter, thread};

const MAX_THREADS: usize = 8;
const MIN_PER_THREAD: usize = 16;

pub(super) type InboundJob = (Box<Envelope>, NetworkIngressSource);

impl Predecoded {
    fn of(profile: &LocalProfile, envelope: &Envelope) -> Option<Self> {
        let body = envelope.body.as_ref()?;
        let protocol = classify(body)?;
        let sender_wire_id = match body {
            Body::StaticGroup(payload) => &payload.sender_device_id,
            Body::Transport(payload) => &payload.sender_device_id,
            _ => return None,
        };
        let group_id = decode_group_id(&envelope.group_id)?;
        let group = profile.groups.receive_group(group_id)?;
        let mut senders = group.members.values().filter(|member| {
            &wire_device_id_from_public_key(&member.signing_public_key) == sender_wire_id
        });
        let member = senders.next().filter(|_| senders.next().is_none())?;
        let plaintext =
            decode_group_application(group_id, group, member, envelope, protocol).ok()?;
        Some(Self {
            signer: member.signing_public_key,
            plaintext,
        })
    }
}

pub(super) fn predecode(profile: &LocalProfile, batch: &[InboundJob]) -> Vec<Option<Predecoded>> {
    let decode = |jobs: &[InboundJob]| {
        jobs.iter()
            .map(|(envelope, _)| Predecoded::of(profile, envelope))
            .collect::<Vec<_>>()
    };
    let threads = thread::available_parallelism()
        .map_or(1, |count| count.get())
        .min(MAX_THREADS)
        .min(batch.len() / MIN_PER_THREAD);
    if threads < 2 {
        return decode(batch);
    }
    thread::scope(|scope| {
        batch
            .chunks(batch.len().div_ceil(threads))
            .map(|jobs| (jobs.len(), scope.spawn(move || decode(jobs))))
            .collect::<Vec<_>>()
            .into_iter()
            .flat_map(|(len, worker)| {
                worker
                    .join()
                    .unwrap_or_else(|_| iter::repeat_with(|| None).take(len).collect())
            })
            .collect()
    })
}
