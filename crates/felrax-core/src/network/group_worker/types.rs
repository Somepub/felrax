use crate::{
    felrax_message::{ApplicationContent, Envelope},
    group::{GroupId, GroupProtocol},
    network::bus::{PublishObserver, PublishPolicy},
    network::monitor::NetworkIngressSource,
};
use crossbeam_channel::Sender;

#[derive(Debug, Clone)]
pub struct DecodedGroupApplication {
    pub envelope: Envelope,
    pub group_id: GroupId,
    pub group_name: String,
    pub content: ApplicationContent,
    pub sender_device_id: String,
    pub sender_public_key: [u8; 32],
    pub self_sender: bool,
    pub member_activated: bool,
    pub transport_size: usize,
    pub source: NetworkIngressSource,
}

#[derive(Debug)]
pub enum GroupMessageWorkerResult {
    Application(DecodedGroupApplication),
    ProfileChanged,
    OutboundCompleted(Vec<OutboundObjectUpdate>),
    PliCompleted { group_id: GroupId, success: bool },
}

#[derive(Debug, Clone)]
pub struct OutboundObjectUpdate {
    pub object_id: String,
    pub group_id: GroupId,
    pub envelope_bytes: usize,
}

#[derive(Debug, Clone)]
pub struct OutboundGroupMessage {
    pub group_id: GroupId,
    pub group_name: String,
    pub protocol: GroupProtocol,
    pub epoch: u64,
    pub summary: String,
    pub content: ApplicationContent,
    pub policy: PublishPolicy,
    pub publication: Option<PublishObserver>,
    pub object_id: Option<String>,
    pub is_pli: bool,
}

pub(super) enum GroupWorkerJob {
    Inbound {
        envelope: Envelope,
        source: NetworkIngressSource,
    },
    Outbound(Vec<OutboundGroupMessage>),
    Barrier(Sender<()>),
    Stop(Sender<()>),
}

#[derive(Debug, Clone, Copy, Default)]
pub struct GroupMessageWorkerSnapshot {
    pub queued: usize,
    pub processed: u64,
    pub failed: u64,
    pub coalesced: u64,
    pub deduplicated: u64,
    pub gaps_held: u64,
    pub gaps_recovered: u64,
    pub gaps_expired: u64,
    pub last_work_ms: u64,
}
