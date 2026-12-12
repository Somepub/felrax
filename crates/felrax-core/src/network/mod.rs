//! Message delivery and network status for the runtime.

pub mod bus;
pub mod monitor;
pub mod protocol_worker;

use crate::{
    envelope::{EnvelopeBuilder, EnvelopeError},
    felrax_message::{Command, Envelope},
    group::{GroupId, MemberStatus},
    network::{bus::PublishPolicy, protocol_worker::OutboundGroupMessage},
    platform::try_get_platform_context,
    profile::ProfileStoreHandle,
};

#[derive(Debug, thiserror::Error)]
pub enum NetworkError {
    #[error("Invalid network body")]
    InvalidNetworkBody,

    #[error("Invalid network command")]
    InvalidNetworkCommand,

    #[error(transparent)]
    Envelope(#[from] EnvelopeError),
}

pub fn publish(env: Envelope) {
    let _ = try_publish(env);
}

pub fn try_publish(env: Envelope) -> bool {
    if let Some(ctx) = try_get_platform_context() {
        !matches!(
            ctx.network.send_envelope(env),
            bus::PublishDisposition::Failed
        )
    } else {
        log::debug!("dropping outbound envelope before platform initialization");
        false
    }
}

pub fn publish_with_policy(env: Envelope, policy: bus::PublishPolicy) {
    let Some(ctx) = try_get_platform_context() else {
        log::debug!("dropping outbound envelope before platform initialization");
        return;
    };
    ctx.network.send_envelope_with_policy(env, None, policy);
}

pub fn publish_group_command(
    profile_store: &ProfileStoreHandle,
    group_id: GroupId,
    command: Command,
) -> anyhow::Result<()> {
    let (identity, epoch, protocol) = {
        let profile = profile_store.profile();
        let profile = profile.read();
        let group = profile
            .groups
            .send_group(group_id)
            .ok_or_else(|| anyhow::anyhow!("group is not enabled for sending"))?;
        anyhow::ensure!(
            group
                .members
                .get(profile.identity.device_id())
                .is_some_and(|member| member.status == MemberStatus::Active),
            "local device is not an active group member"
        );
        (profile.identity.clone(), group.key_epoch, group.protocol)
    };
    let content = EnvelopeBuilder::command(&identity, group_id, 0, command);
    let Some(ctx) = try_get_platform_context() else {
        anyhow::bail!("platform is not initialized");
    };
    let queued = ctx
        .protocol_worker
        .submit_group_messages(vec![OutboundGroupMessage {
            group_id,
            group_name: profile_store
                .profile()
                .read()
                .groups
                .name_for_id(group_id)
                .map(str::to_owned)
                .unwrap_or_else(|| group_id.to_string()),
            protocol,
            epoch,
            summary: "action=update kind=group-member".to_owned(),
            content,
            sequence: 0,
            policy: PublishPolicy::default(),
            publication: None,
            object_id: None,
            is_pli: false,
        }]);
    if !queued {
        anyhow::bail!("group-message worker queue is unavailable");
    }
    Ok(())
}

pub fn publish_tracked(
    env: Envelope,
    observer: bus::PublishObserver,
    group_id: GroupId,
) -> bus::PublishDisposition {
    let Some(ctx) = try_get_platform_context() else {
        observer.update(
            group_id,
            bus::PublishUpdateKind::Failed {
                reason: "platform is not initialized".to_owned(),
            },
        );
        return bus::PublishDisposition::Failed;
    };
    ctx.network
        .send_envelope_tracked(env, Some((observer, group_id)))
}

pub fn publish_tracked_with_policy(
    env: Envelope,
    observer: bus::PublishObserver,
    group_id: GroupId,
    policy: bus::PublishPolicy,
) -> bus::PublishDisposition {
    let Some(ctx) = try_get_platform_context() else {
        observer.update(
            group_id,
            bus::PublishUpdateKind::Failed {
                reason: "platform is not initialized".to_owned(),
            },
        );
        return bus::PublishDisposition::Failed;
    };
    ctx.network
        .send_envelope_with_policy(env, Some((observer, group_id)), policy)
}
