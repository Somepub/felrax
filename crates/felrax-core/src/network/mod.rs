use crate::{
    envelope::{EnvelopeBuilder, EnvelopeError},
    felrax_message::{Command, Envelope, MlsMessageKind},
    group::{GroupId, mls},
    platform::{get_platform_context, try_get_platform_context},
    profile::ProfileStoreHandle,
};
use prost::Message as _;

pub mod bus;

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
    if let Some(ctx) = try_get_platform_context() {
        ctx.network.send_envelope(env);
    } else {
        log::debug!("dropping outbound envelope before platform initialization");
    }
}

pub fn publish_with_policy(env: Envelope, policy: bus::PublishPolicy) {
    let ctx = get_platform_context();
    ctx.network.send_envelope_with_policy(env, None, policy);
}

pub fn publish_group_command(
    profile_store: &ProfileStoreHandle,
    group_id: GroupId,
    command: Command,
) -> anyhow::Result<()> {
    let sequence = profile_store.next_sequence();
    let (identity, epoch) = {
        let profile = profile_store.profile();
        let profile = profile.read();
        let group = profile
            .groups
            .send_group(group_id)
            .ok_or_else(|| anyhow::anyhow!("group is not enabled for sending"))?;
        (profile.identity.clone(), group.key_epoch)
    };
    let content = EnvelopeBuilder::command(&identity, group_id, sequence, command);
    let message = profile_store.edit(|profile| {
        mls::encrypt_application_message(&mut profile.identity, group_id, &content.encode_to_vec())
    })?;
    publish(EnvelopeBuilder::mls(
        group_id,
        MlsMessageKind::MlsApplication,
        epoch,
        message,
    ));
    Ok(())
}

pub fn publish_tracked(
    env: Envelope,
    observer: bus::PublishObserver,
    group_id: GroupId,
) -> bus::PublishDisposition {
    let ctx = get_platform_context();
    ctx.network
        .send_envelope_tracked(env, Some((observer, group_id)))
}

pub fn publish_tracked_with_policy(
    env: Envelope,
    observer: bus::PublishObserver,
    group_id: GroupId,
    policy: bus::PublishPolicy,
) -> bus::PublishDisposition {
    let ctx = get_platform_context();
    ctx.network
        .send_envelope_with_policy(env, Some((observer, group_id)), policy)
}
