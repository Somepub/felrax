//! Roster merging for invites and roster syncs.

use super::group;
pub(super) fn merge_group_roster<'a>(
    existing: &mut group::Group,
    members: impl Iterator<Item = &'a group::GroupMember>,
    sender_device_id: &str,
) -> usize {
    let owner_device_id = existing.owner_device_id.clone();
    let mut added = 0;
    for member in members {
        let Some(previous) = existing.members.get(&member.device_id) else {
            existing.add_or_update_member(member.clone());
            added += 1;
            continue;
        };
        if member.joined_at < previous.joined_at
            || (member.joined_at == previous.joined_at
                && previous.status == group::MemberStatus::Revoked
                && member.status != group::MemberStatus::Revoked)
            || (member.joined_at == previous.joined_at
                && previous.status == group::MemberStatus::Active
                && member.status == group::MemberStatus::Pending)
        {
            continue;
        }
        let mut updated = member.clone();
        if previous.signing_public_key == updated.signing_public_key
            && previous.status == group::MemberStatus::Active
            && updated.status == group::MemberStatus::Active
        {
            updated.live_until = previous.live_until;
        }
        if sender_device_id != owner_device_id && updated.role != previous.role {
            updated.role = previous.role;
        }
        existing.add_or_update_member(updated);
    }
    added
}

#[cfg(test)]
mod tests {
    use super::{group, merge_group_roster};
    use crate::profile::Identity;

    #[test]
    fn incomplete_full_roster_does_not_delete_an_existing_member() {
        let owner = Identity::generate();
        let retained = Identity::generate();
        let newcomer = Identity::generate();
        let mut group = group::Group::new("kelw", &owner);
        group.add_or_update_member(group::GroupMember::from_identity(
            &retained,
            group::MemberRole::Member,
        ));
        let incoming = [
            group::GroupMember::from_identity(&owner, group::MemberRole::Owner),
            group::GroupMember::from_identity(&newcomer, group::MemberRole::Member),
        ];

        merge_group_roster(&mut group, incoming.iter(), owner.device_id());

        assert!(group.members.contains_key(retained.device_id()));
        assert!(group.members.contains_key(newcomer.device_id()));
    }

    #[test]
    fn stale_roster_cannot_resurrect_a_revoked_member() {
        let owner = Identity::generate();
        let member = Identity::generate();
        let mut group = group::Group::new("kelw", &owner);
        let mut revoked = group::GroupMember::from_identity(&member, group::MemberRole::Member);
        revoked.status = group::MemberStatus::Revoked;
        revoked.revoked_at = Some(10);
        let joined_at = revoked.joined_at;
        group.add_or_update_member(revoked);
        let mut stale = group::GroupMember::from_identity(&member, group::MemberRole::Member);
        stale.joined_at = joined_at;

        merge_group_roster(&mut group, [&stale].into_iter(), owner.device_id());

        assert_eq!(
            group.members[member.device_id()].status,
            group::MemberStatus::Revoked
        );
    }

    #[test]
    fn only_owner_roster_updates_can_change_existing_member_roles() {
        let owner = Identity::generate();
        let admin = Identity::generate();
        let member = Identity::generate();
        let mut group = group::Group::new("kelw", &owner);
        group.add_or_update_member(group::GroupMember::from_identity(
            &admin,
            group::MemberRole::Admin,
        ));
        group.add_or_update_member(group::GroupMember::from_identity(
            &member,
            group::MemberRole::Member,
        ));
        let mut stale = group.members[member.device_id()].clone();
        stale.role = group::MemberRole::Admin;

        merge_group_roster(&mut group, [&stale].into_iter(), admin.device_id());
        assert_eq!(
            group.members[member.device_id()].role,
            group::MemberRole::Member
        );

        merge_group_roster(&mut group, [&stale].into_iter(), owner.device_id());
        assert_eq!(
            group.members[member.device_id()].role,
            group::MemberRole::Admin
        );
    }

    #[test]
    fn a_new_invite_can_restore_a_previously_revoked_member() {
        let owner = Identity::generate();
        let member = Identity::generate();
        let mut group = group::Group::new("kelw", &owner);
        let mut revoked = group::GroupMember::from_identity(&member, group::MemberRole::Member);
        revoked.joined_at = 10;
        revoked.status = group::MemberStatus::Revoked;
        revoked.revoked_at = Some(20);
        group.add_or_update_member(revoked);
        let mut reinvite = group::GroupMember::from_identity(&member, group::MemberRole::Member);
        reinvite.joined_at = 21;
        reinvite.status = group::MemberStatus::Pending;
        reinvite.invite_id = Some("new-invite".to_owned());

        merge_group_roster(&mut group, [&reinvite].into_iter(), owner.device_id());

        let restored = &group.members[member.device_id()];
        assert_eq!(restored.status, group::MemberStatus::Pending);
        assert_eq!(restored.invite_id.as_deref(), Some("new-invite"));
    }
}
