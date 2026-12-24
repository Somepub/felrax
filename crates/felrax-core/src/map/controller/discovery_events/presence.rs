//! Group presence heartbeats.

use super::{
    ControllerResult, DEFAULT_PRESENCE_TTL_SECS, MapController, MapError, MemberStatus,
    NetworkIngressSource, discovery, display_group_id, now_ts, short_binary_id,
};
use crate::felrax_discovery::GroupPresence;

impl MapController {
    pub(super) fn receive_presence(
        &mut self,
        presence: GroupPresence,
        source: NetworkIngressSource,
    ) -> Result<ControllerResult, MapError> {
        if source != NetworkIngressSource::Stream {
            return Ok(ControllerResult::unchanged());
        }
        let now = now_ts().seconds.max(0) as u64;
        let Some(group_ids) = discovery::decode_presence_group_ids(&presence) else {
            log::warn!("Dropping group presence with invalid group IDs");
            return Ok(ControllerResult::unchanged());
        };
        let Ok(member_id): Result<[u8; 8], _> = presence.member_id.as_slice().try_into() else {
            log::warn!("Dropping group presence with invalid member ID");
            return Ok(ControllerResult::unchanged());
        };
        if presence.expires_at < now {
            log::trace!("Ignoring expired group presence");
            return Ok(ControllerResult::unchanged());
        }
        if presence.observed_at > now.saturating_add(30) {
            log::warn!("Dropping group presence from a clock over 30 seconds ahead");
            return Ok(ControllerResult::unchanged());
        }
        if presence.expires_at
            > presence
                .observed_at
                .saturating_add(DEFAULT_PRESENCE_TTL_SECS)
        {
            log::warn!("Dropping group presence with an invalid lifetime");
            return Ok(ControllerResult::unchanged());
        }
        let (members, roster_refresh_groups) = {
            let profile = self.profile.read();
            let mut members = Vec::new();
            let mut roster_refresh_groups = Vec::new();
            for group_id in group_ids {
                let Some(group) = profile
                    .groups
                    .entries
                    .values()
                    .find(|group| group.id == group_id)
                else {
                    log::debug!(
                        "Ignoring group presence for unknown group group={} member={}",
                        display_group_id(group_id),
                        short_binary_id(&member_id)
                    );
                    continue;
                };
                let matches = group
                    .members
                    .values()
                    .filter(|member| {
                        member.status == MemberStatus::Active
                            && discovery::member_fingerprint(&member.signing_public_key)
                                == member_id
                    })
                    .collect::<Vec<_>>();
                match matches.as_slice() {
                    [member] => members.push((group_id, (*member).clone())),
                    [] => {
                        log::debug!(
                            "Ignoring group presence for unknown member group=\"{}\" ({}) member={}",
                            group.name,
                            display_group_id(group_id),
                            short_binary_id(&member_id)
                        );
                        roster_refresh_groups.push(group_id);
                    }
                    _ => log::warn!(
                        "Ignoring group presence with ambiguous member ID group=\"{}\" ({}) member={}",
                        group.name,
                        display_group_id(group_id),
                        short_binary_id(&member_id)
                    ),
                }
            }
            (members, roster_refresh_groups)
        };
        for group_id in roster_refresh_groups {
            discovery::request_group_roster(&self.profile_store, &self.discovery, group_id, now);
        }
        let Some((_, signer)) = members.first() else {
            return Ok(ControllerResult::unchanged());
        };
        if members
            .iter()
            .any(|(_, member)| member.signing_public_key != signer.signing_public_key)
            || !discovery::verify_group_presence(&presence, &signer.signing_public_key)
        {
            log::warn!("Dropping group presence with invalid signature");
            return Ok(ControllerResult::unchanged());
        }
        let ui_changed = members
            .into_iter()
            .fold(false, |changed, (group_id, member)| {
                let member_changed = self
                    .observe_group_member_activity(
                        group_id,
                        &member.device_id,
                        member.signing_public_key,
                        discovery::valid_display_name(&presence.display_name)
                            .then_some(presence.display_name.as_str()),
                        presence.observed_at,
                    )
                    .unwrap_or(false);
                changed || member_changed
            });
        Ok(ControllerResult {
            map_changed: false,
            ui_changed,
        })
    }
}
