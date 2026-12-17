use super::{
    BTreeMap, BTreeSet, GroupId, GroupMember, MemberStatus, NearbyInviteRequest,
    OUTBOUND_INVITE_TTL_SECONDS, ProfileStoreHandle, active_service, discovery_packet, group,
    short_binary_id,
};

pub fn publish_group_roster(
    profile_store: &ProfileStoreHandle,
    group_id: GroupId,
    now: u64,
) -> anyhow::Result<()> {
    publish_group_roster_to_targets(
        profile_store,
        group_id,
        now,
        |member| member.status == MemberStatus::Active,
        None,
    )
}

pub(crate) fn publish_group_roster_to_device(
    profile_store: &ProfileStoreHandle,
    group_id: GroupId,
    target_device_id: &str,
    now: u64,
) -> anyhow::Result<()> {
    publish_group_roster_to_targets(
        profile_store,
        group_id,
        now,
        |member| member.device_id == target_device_id && member.status == MemberStatus::Active,
        Some(target_device_id),
    )
}

fn publish_group_roster_to_targets(
    profile_store: &ProfileStoreHandle,
    group_id: GroupId,
    now: u64,
    include_target: impl Fn(&GroupMember) -> bool,
    force_full_target: Option<&str>,
) -> anyhow::Result<()> {
    let profile = profile_store.profile();
    let profile = profile.read();
    let identity = profile.identity.clone();
    let group = profile
        .groups
        .entries
        .values()
        .find(|group| group.id == group_id)
        .ok_or_else(|| anyhow::anyhow!("group not found"))?;

    let targets = group
        .members
        .values()
        .filter(|member| include_target(member) && member.device_id != identity.device_id())
        .cloned()
        .collect::<Vec<_>>();
    let snapshot = group.members.clone();
    let group_name = group.name.clone();
    let owner_device_id = group.owner_device_id.clone();
    let protocol = group.protocol;
    drop(profile);
    let Some(service) = active_service() else {
        anyhow::bail!("discovery service is unavailable")
    };
    let revision = service.next_roster_revision(group_id, &snapshot);

    for target in targets {
        let target_device_id = target.device_id.clone();
        let target_signing_public_key = target.signing_public_key;
        let invite_id = uuid::Uuid::new_v4().to_string();
        let previous = service.published_roster(group_id, &target_device_id);
        let force_full = force_full_target == Some(target_device_id.as_str());
        if !force_full
            && previous
                .as_ref()
                .is_some_and(|previous| previous.revision == revision)
        {
            continue;
        }
        let full_roster = force_full
            || previous
                .as_ref()
                .is_none_or(|previous| previous.revision.saturating_add(1) != revision);
        let members = if full_roster {
            snapshot.clone()
        } else {
            let previous = previous.as_ref().expect("delta has previous roster");
            let mandatory = [
                identity.device_id().to_owned(),
                owner_device_id.clone(),
                target_device_id.clone(),
            ]
            .into_iter()
            .collect::<BTreeSet<_>>();
            snapshot
                .iter()
                .filter(|(device_id, member)| {
                    mandatory.contains(*device_id)
                        || previous.members.get(*device_id) != Some(*member)
                })
                .map(|(device_id, member)| (device_id.clone(), member.clone()))
                .collect::<BTreeMap<_, _>>()
        };
        let removed_device_ids = if full_roster {
            Vec::new()
        } else {
            previous
                .as_ref()
                .into_iter()
                .flat_map(|previous| previous.members.keys())
                .filter(|device_id| !snapshot.contains_key(*device_id))
                .cloned()
                .collect()
        };
        let mut request = NearbyInviteRequest {
            request_id: invite_id.clone(),
            invite_id,
            discovery_id: String::new(),
            group_id,
            welcome: Vec::new(),
            group_name: group_name.clone(),
            owner_device_id: owner_device_id.clone(),
            members,
            sender_device_id: String::new(),
            sender_signing_public_key: [0; 32],
            target_signing_public_key,
            expires_at: now.saturating_add(OUTBOUND_INVITE_TTL_SECONDS),
            protocol,
            static_key_packages: Vec::new(),
            roster_sync: true,
            audit_log: Vec::new(),
            full_roster,
            removed_device_ids,
            roster_epoch: service.roster_epoch.to_vec(),
            roster_revision: revision,
            signature: Vec::new(),
        };
        request.sign(&identity);
        let Some(packet) = request.to_proto() else {
            anyhow::bail!("unable to encode group roster")
        };
        if !service.publish_packet(discovery_packet::Body::Invite(packet)) {
            log::warn!(
                "Unable to publish group roster target={} group={}",
                short_binary_id(&target_signing_public_key),
                group::display_group_id(group_id)
            );
        } else {
            service.record_published_roster(group_id, target_device_id, revision, snapshot.clone());
        }
    }
    Ok(())
}
