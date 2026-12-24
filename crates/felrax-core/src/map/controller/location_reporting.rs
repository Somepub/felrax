//! Location reporting for map controller.

use super::{
    GpsLocation, GpsOrigin, GroupId, MapController, MemberStatus, PRESENCE_LIVE_WINDOW_SECS,
    display_group_id, distance_meters, now_ts,
};
impl MapController {
    pub(super) fn same_pli_fix(left: &GpsLocation, right: &GpsLocation) -> bool {
        left.origin == right.origin
            && left.timestamp == right.timestamp
            && left.latitude == right.latitude
            && left.longitude == right.longitude
    }

    pub(super) fn observe_group_member_activity(
        &self,
        group_id: GroupId,
        device_id: &str,
        signing_public_key: [u8; 32],
        display_name: Option<&str>,
        seen_at: u64,
    ) -> Option<bool> {
        let member_state = self
            .profile
            .read()
            .groups
            .entries
            .values()
            .find(|group| group.id == group_id)
            .and_then(|group| group.members.get(device_id))
            .map(|member| (member.status, member.signing_public_key))?;

        if member_state.1 != signing_public_key || member_state.0 == MemberStatus::Revoked {
            return None;
        }

        if member_state.0 == MemberStatus::Active {
            let changed = if let Some(member) = self
                .profile
                .write()
                .groups
                .entries
                .values_mut()
                .find(|group| group.id == group_id)
                .and_then(|group| group.members.get_mut(device_id))
            {
                let callsign_changed = display_name
                    .filter(|display_name| !display_name.is_empty())
                    .is_some_and(|display_name| member.display_name != display_name);
                let live_until = seen_at.saturating_add(PRESENCE_LIVE_WINDOW_SECS);
                let presence_changed = member.live_until != Some(live_until);
                if let Some(display_name) =
                    display_name.filter(|display_name| !display_name.is_empty())
                {
                    member.display_name = display_name.to_owned();
                }
                let changed =
                    callsign_changed || member.last_seen != Some(seen_at) || presence_changed;
                member.last_seen = Some(seen_at);
                member.live_until = Some(live_until);
                changed
            } else {
                false
            };
            return Some(changed);
        }

        let invite_id = self.profile_store.edit(|profile| {
            let member = profile
                .groups
                .entries
                .values_mut()
                .find(|group| group.id == group_id)
                .and_then(|group| group.members.get_mut(device_id))?;
            if member.status != MemberStatus::Pending
                || member.signing_public_key != signing_public_key
            {
                return None;
            }
            let invite_id = member.invite_id.take();
            member.status = MemberStatus::Active;
            member.revoked_at = None;
            member.last_seen = Some(seen_at);
            member.live_until = Some(seen_at.saturating_add(PRESENCE_LIVE_WINDOW_SECS));
            Some(invite_id)
        })?;

        if let Some(invite_id) = invite_id {
            self.discovery.complete_outbound_invite(&invite_id);
        }
        log::info!(
            "Activated accepted group member group={} device={}",
            display_group_id(group_id),
            device_id
        );
        Some(true)
    }

    pub(super) fn pli_report_due(&mut self, location: &GpsLocation) -> bool {
        self.pli_should_report(location)
    }

    pub(super) fn mark_pli_completed(&mut self, location: &GpsLocation) {
        let now = now_ts().seconds.max(0) as u64;
        self.last_pli_broadcast_at = Some(now);
        self.last_pli_origin = Some(location.origin);
        self.last_pli_location = Some(location.clone());
        self.map_state
            .read()
            .location_report
            .write()
            .last_pli_sent_at = Some(now);
    }

    pub(super) fn pli_should_report(&self, location: &GpsLocation) -> bool {
        let (enabled, interval, movement_threshold, max_silence) = {
            let profile = self.profile.read();
            (
                profile.settings.location_enabled
                    && !profile.groups.active_location_groups().is_empty(),
                profile.settings.location_interval_seconds() as u64,
                profile.settings.location_movement_threshold_meters(),
                profile.settings.location_max_silence_seconds(),
            )
        };

        if !enabled {
            return false;
        }

        let now = now_ts().seconds.max(0) as u64;
        // Report the first fix after a manual/GPS switch without waiting for the interval.
        if self.last_pli_origin != Some(location.origin) {
            return true;
        }
        let Some(last_at) = self.last_pli_broadcast_at else {
            return true;
        };
        let elapsed = now.saturating_sub(last_at);
        if elapsed < interval {
            return false;
        }
        // Keep peer markers fresh even when the device is stationary.
        if elapsed >= max_silence {
            return true;
        }
        let Some(previous) = self.last_pli_location.as_ref() else {
            return true;
        };
        if location.origin == GpsOrigin::Manual {
            return previous.latitude != location.latitude
                || previous.longitude != location.longitude;
        }
        let accuracy_threshold = (previous.accuracy.min(location.accuracy) * 0.35).clamp(0.0, 5.0);
        distance_meters(previous, location) >= movement_threshold.max(accuracy_threshold)
    }

    pub(super) fn pli_refresh_due(&self, location: &GpsLocation) -> bool {
        self.pli_should_report(location)
    }

    pub(crate) fn pli_skip_reason(&self, location: &GpsLocation) -> &'static str {
        let profile = self.profile.read();
        if !profile.settings.location_enabled {
            return "location disabled";
        }
        if profile.groups.active_location_groups().is_empty() {
            return "no active location groups";
        }
        let now = now_ts().seconds.max(0) as u64;
        let interval = profile.settings.location_interval_seconds() as u64;
        if self.last_pli_origin == Some(location.origin)
            && self
                .last_pli_broadcast_at
                .is_some_and(|last| now.saturating_sub(last) < interval)
        {
            return "report interval not reached";
        }
        if profile.settings.location_smart_movement {
            return "movement below threshold";
        }
        "waiting for PLI worker"
    }
}
