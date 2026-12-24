//! Accepted and declined invite decisions.

use super::{
    ControllerResult, MapController, MapError, discovery, display_group_id, group, now_ts,
};
use crate::felrax_discovery::InviteDecision;

impl MapController {
    pub(super) fn receive_invite_decision(
        &mut self,
        decision: InviteDecision,
    ) -> Result<ControllerResult, MapError> {
        let now = now_ts().seconds.max(0) as u64;
        if !decision.verify(now) {
            log::warn!("Dropping invalid or expired invite decision");
            return Ok(ControllerResult::unchanged());
        }
        let Some(group_id) = group::decode_group_id(&decision.group_id) else {
            return Ok(ControllerResult::unchanged());
        };
        let Some(invite_id) = decision.invite_id() else {
            return Ok(ControllerResult::unchanged());
        };
        self.discovery.complete_outbound_invite(&invite_id);
        let Some(device_id) = decision.sender_device_id() else {
            return Ok(ControllerResult::unchanged());
        };
        let transition = self.profile_store.edit(|profile| {
            let existing = profile
                .groups
                .entries
                .values_mut()
                .find(|group| group.id == group_id)?;
            let member = existing.members.get_mut(&device_id)?;
            if member.status != group::MemberStatus::Pending
                || member.invite_id.as_deref() != Some(invite_id.as_str())
                || member.signing_public_key.as_slice() != decision.signing_public_key.as_slice()
            {
                return None;
            }
            member.invite_id = None;
            if decision.accepted {
                member.status = group::MemberStatus::Active;
                member.last_seen = Some(decision.decided_at);
                Some(true)
            } else {
                member.status = group::MemberStatus::Revoked;
                member.revoked_at = Some(decision.decided_at);
                Some(true)
            }
        });

        let Some(changed) = transition else {
            return Ok(ControllerResult::unchanged());
        };
        if let Err(error) = discovery::publish_group_roster(&self.profile_store, group_id, now) {
            log::debug!(
                "Unable to publish group roster after invite decision group={}: {error}",
                display_group_id(group_id)
            );
        }
        if decision.accepted {
            let profile = self.profile.read();
            if let Some(group) = profile
                .groups
                .entries
                .values()
                .find(|group| group.id == group_id)
            {
                let _ = self
                    .discovery
                    .publish_group_presence(&profile.identity, group, now);
            }
        }
        Ok(ControllerResult {
            map_changed: false,
            ui_changed: changed,
        })
    }
}
