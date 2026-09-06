use super::*;

pub fn maintain_local(
    identity: &Identity,
    groups: &Groups,
    location_reporting_enabled: bool,
    now: u64,
) {
    let Some(service) = active_service() else {
        return;
    };
    let (announcement, presence_groups, presence_due, response_due) = {
        let mut state = service.state.lock();
        let schedule = &mut state.local_schedule;
        let identity_changed = schedule.device_id != identity.device_id()
            || schedule.display_name != identity.callsign;
        schedule.device_id = identity.device_id().to_owned();
        schedule.display_name.clone_from(&identity.callsign);
        if schedule.discovery_id.is_empty() {
            schedule.discovery_id = uuid::Uuid::new_v4().to_string();
        }
        let announcement_due = identity_changed
            || now.saturating_sub(schedule.last_announcement_at) >= ANNOUNCEMENT_INTERVAL_SECONDS;
        let presence_due =
            now.saturating_sub(schedule.last_presence_at) >= PRESENCE_REFRESH_INTERVAL_SECS;
        let response_due =
            schedule.response_pending && now.saturating_sub(schedule.last_response_at) >= 2;
        if !(announcement_due || response_due || presence_due) {
            return;
        }
        let announcement =
            (announcement_due || response_due).then(|| schedule.discovery_id.clone());
        let presence_groups = if presence_due {
            schedule.last_group_activity.retain(|_, observed_at| {
                now.saturating_sub(*observed_at) <= PRESENCE_REFRESH_INTERVAL_SECS
            });
            groups
                .entries
                .values()
                .filter_map(|group| {
                    let member = group.members.get(identity.device_id())?;
                    if member.status != MemberStatus::Active
                        || (location_reporting_enabled
                            && group.enabled
                            && group.send
                            && group.location_send)
                        || schedule
                            .last_group_activity
                            .get(&group.id)
                            .is_some_and(|observed_at| {
                                now.saturating_sub(*observed_at) < PRESENCE_REFRESH_INTERVAL_SECS
                            })
                    {
                        None
                    } else {
                        Some(group.id)
                    }
                })
                .collect()
        } else {
            Vec::new()
        };
        (announcement, presence_groups, presence_due, response_due)
    };
    let announcement_published = if let Some(discovery_id) = announcement {
        let mut announcement = NearbyDevice {
            discovery_id,
            device_id: identity.device_id().to_owned(),
            display_name: identity.callsign.clone(),
            signing_public_key: identity.signing_public_key(),
            encryption_public_key: identity.encryption_public_key(),
            capabilities: vec!["network".to_owned(), "presence".to_owned()],
            expires_at: now + 600,
            signature: Vec::new(),
        };
        announcement.sign(identity);
        service
            .state
            .lock()
            .local_discovery_ids
            .insert(announcement.discovery_id.clone());
        announcement.to_proto().map_or_else(
            || {
                log::error!("Unable to encode local discovery announcement ID");
                false
            },
            |announcement| publish_packet(discovery_packet::Body::Announcement(announcement)),
        )
    } else {
        false
    };
    let presence_published =
        presence_due && publish_group_presence_for_groups(identity, presence_groups, now);
    let mut state = service.state.lock();
    let schedule = &mut state.local_schedule;
    if announcement_published {
        schedule.last_announcement_at = now;
    }
    if response_due {
        schedule.last_response_at = now;
        schedule.response_pending = false;
    }
    if presence_published {
        schedule.last_presence_at = now;
    }
}

pub fn observe_local_group_activity(group_id: GroupId, now: u64) {
    if let Some(service) = active_service() {
        service.observe_local_group_activity(group_id, now);
    }
}

pub fn publish_group_presence(identity: &Identity, group_id: GroupId, now: u64) -> bool {
    publish_group_presence_for_groups(identity, [group_id], now)
}

pub fn publish_group_presence_for_groups(
    identity: &Identity,
    group_ids: impl IntoIterator<Item = GroupId>,
    now: u64,
) -> bool {
    group_presence_packets(identity, group_ids, now)
        .into_iter()
        .fold(true, |published, presence| {
            published && publish_packet(discovery_packet::Body::Presence(presence))
        })
}

pub(super) fn group_presence_packets(
    identity: &Identity,
    group_ids: impl IntoIterator<Item = GroupId>,
    now: u64,
) -> Vec<WireGroupPresence> {
    let mut group_ids = group_ids.into_iter().collect::<Vec<_>>();
    group_ids.sort_unstable();
    group_ids.dedup();
    group_ids
        .chunks(PRESENCE_GROUPS_PER_PACKET)
        .map(|group_ids| {
            let mut presence = WireGroupPresence {
                group_ids: group_ids
                    .iter()
                    .map(|group_id| group_id.to_be_bytes().to_vec())
                    .collect(),
                member_id: member_fingerprint(&identity.signing_public_key()).to_vec(),
                observed_at: now,
                expires_at: now + DEFAULT_PRESENCE_TTL_SECS,
                signature: Vec::new(),
            };
            presence.signature = identity
                .sign_bytes(&presence_signing_bytes(&presence))
                .to_vec();
            presence
        })
        .collect()
}

pub(crate) fn decode_presence_group_ids(presence: &WireGroupPresence) -> Option<Vec<GroupId>> {
    if presence.group_ids.is_empty() || presence.group_ids.len() > PRESENCE_GROUPS_PER_PACKET {
        return None;
    }
    let group_ids = presence
        .group_ids
        .iter()
        .map(|group_id| group::decode_group_id(group_id))
        .collect::<Option<Vec<_>>>()?;
    (group_ids.iter().all(|group_id| *group_id != group::UNSET)
        && group_ids.windows(2).all(|pair| pair[0] < pair[1]))
    .then_some(group_ids)
}

pub(crate) fn member_fingerprint(signing_public_key: &[u8; 32]) -> [u8; 8] {
    let mut prefix = [0u8; 8];
    let prefix_len = signing_public_key.len().min(prefix.len());
    prefix[..prefix_len].copy_from_slice(&signing_public_key[..prefix_len]);
    prefix
}

pub(crate) fn verify_group_presence(
    presence: &WireGroupPresence,
    signing_public_key: &[u8; 32],
) -> bool {
    let Ok(key) = VerifyingKey::from_bytes(signing_public_key) else {
        return false;
    };
    let Ok(signature): Result<[u8; 64], _> = presence.signature.as_slice().try_into() else {
        return false;
    };
    key.verify(
        &presence_signing_bytes(presence),
        &Signature::from_bytes(&signature),
    )
    .is_ok()
}

pub(super) fn presence_signing_bytes(presence: &WireGroupPresence) -> Vec<u8> {
    let mut unsigned = presence.clone();
    unsigned.signature.clear();
    unsigned.encode_to_vec()
}

pub fn observe_remote_announcement(discovery_id: &str, device_id: &str) {
    if let Some(service) = active_service() {
        service.observe_remote_announcement(discovery_id, device_id);
    }
}

pub fn publish_packet(body: discovery_packet::Body) -> bool {
    active_service().is_some_and(|service| service.publish_packet(body))
}
