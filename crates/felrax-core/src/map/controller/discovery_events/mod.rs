//! Authorize discovery changes against local membership before applying group state.
//! Roster snapshots and deltas, lifecycle notifications, and invite decisions meet
//! here. A valid discovery signature alone does not grant membership-management rights.

mod announcement;
mod group_event;
mod invite;
mod invite_decision;
mod presence;
mod roster;

use super::{
    BTreeSet, ControllerResult, DEFAULT_PRESENCE_TTL_SECS, DiscoveryPacket, DiscoveryPayload,
    GroupMemberRole, GroupMemberStatus, GroupProtocol, MapController, MapError, MemberStatus,
    discovery, discovery_packet, display_group_id, group, now_ts, short_binary_id,
    uid_for_public_key,
};
use crate::{network::monitor::NetworkIngressSource, notifications, platform, profile};
use prost::Message as _;
use roster::merge_group_roster;

impl MapController {
    pub(super) fn receive_discovery(
        &mut self,
        payload: &DiscoveryPayload,
        source: NetworkIngressSource,
    ) -> Result<ControllerResult, MapError> {
        let packet = match DiscoveryPacket::decode(payload.packet.as_slice()) {
            Ok(packet) => packet,

            Err(error) => {
                log::warn!("Dropping malformed discovery packet: {}", error);

                return Ok(ControllerResult::unchanged());
            }
        };

        if packet.version != 1 {
            log::warn!(
                "Dropping unsupported discovery packet version={}",
                packet.version
            );

            return Ok(ControllerResult::unchanged());
        }

        let Some(body) = packet.body else {
            return Ok(ControllerResult::unchanged());
        };
        let body = match body {
            discovery_packet::Body::Sealed(sealed) => {
                let profile = self.profile.read();
                match sealed.open(&profile.identity, &profile.groups) {
                    Some(body) => body,
                    None => return Ok(ControllerResult::unchanged()),
                }
            }
            body => body,
        };

        match body {
            discovery_packet::Body::GroupEvent(event) => self.receive_group_event(event),
            discovery_packet::Body::InviteDecision(decision) => {
                self.receive_invite_decision(decision)
            }
            discovery_packet::Body::Presence(presence) => self.receive_presence(presence, source),
            discovery_packet::Body::Invite(invite) => self.receive_invite(invite),
            discovery_packet::Body::Sealed(_) => Ok(ControllerResult::unchanged()),
            discovery_packet::Body::Announcement(announcement) => {
                self.receive_announcement(announcement)
            }
        }
    }
}
