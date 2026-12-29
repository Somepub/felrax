//! Helpers handling for map controller.

use super::{
    ApplicationContent, Cmd, GroupId, LocalMapStore, MapObjectInfo, MapObjectPayload,
    PLI_REMOVE_AFTER_SECS, PliFreshness, PublishPolicy, VecDeque, builder, feature_kind, group,
    now_ts, short_id,
};
pub(crate) fn command_publish_policy(
    content: &ApplicationContent,
    group_id: GroupId,
    own_uid: &str,
) -> PublishPolicy {
    let Some(cmd) = content
        .command
        .as_ref()
        .and_then(|command| command.cmd.as_ref())
    else {
        return PublishPolicy::default();
    };
    let group = group::encode_group_id(group_id);
    let task_uid = match cmd {
        Cmd::AddTask(add) => add.task.as_ref().map(|task| &task.uid),
        Cmd::UpdateTask(update) => update.task.as_ref().map(|task| &task.uid),
        Cmd::RemoveTask(remove) => Some(&remove.uid),
        Cmd::UnshareTask(unshare) => Some(&unshare.uid),
        _ => None,
    };
    if let Some(uid) = task_uid {
        return PublishPolicy {
            coalesce_key: Some((group, format!("task:{uid}").into_bytes())),
            persist_state: true,
            retain_state_history: true,
            expires_at: 0,
            state_tombstone: matches!(cmd, Cmd::RemoveTask(_) | Cmd::UnshareTask(_)),
        };
    }
    match cmd {
        Cmd::UpdatePli(update) => PublishPolicy {
            coalesce_key: Some((group, format!("pli:{own_uid}").into_bytes())),
            persist_state: true,
            retain_state_history: true,
            expires_at: update
                .location
                .as_ref()
                .map_or(content.sent_at, |location| location.ts)
                .saturating_add(PLI_REMOVE_AFTER_SECS),
            state_tombstone: false,
        },
        Cmd::AddFeature(add) => PublishPolicy {
            coalesce_key: add
                .feature
                .as_ref()
                .map(|feature| (group, format!("feature:{}", feature.uid).into_bytes())),
            persist_state: true,
            retain_state_history: false,
            expires_at: 0,
            state_tombstone: false,
        },
        Cmd::UpdateFeature(update) => PublishPolicy {
            coalesce_key: update
                .feature
                .as_ref()
                .map(|feature| (group, format!("feature:{}", feature.uid).into_bytes())),
            persist_state: true,
            retain_state_history: false,
            expires_at: 0,
            state_tombstone: false,
        },
        Cmd::MoveFeature(moved) => PublishPolicy {
            coalesce_key: Some((group, format!("feature:{}", moved.uid).into_bytes())),
            persist_state: false,
            retain_state_history: false,
            expires_at: 0,
            state_tombstone: false,
        },
        Cmd::RemoveFeatures(removed) if removed.uids.len() == 1 => PublishPolicy {
            coalesce_key: Some((group, format!("feature:{}", removed.uids[0]).into_bytes())),
            persist_state: true,
            retain_state_history: false,
            expires_at: 0,
            state_tombstone: true,
        },
        Cmd::PublishCameraSignal(signal) => PublishPolicy {
            coalesce_key: signal.signal.as_ref().map(|signal| {
                (
                    group,
                    format!("camera:{}:{}", signal.from_uid, signal.to_uid).into_bytes(),
                )
            }),
            persist_state: true,
            retain_state_history: false,
            expires_at: content.sent_at.saturating_add(60),
            state_tombstone: false,
        },
        Cmd::UpdateStream(stream) => PublishPolicy {
            coalesce_key: stream
                .stream
                .as_ref()
                .map(|stream| (group, format!("stream:{}", stream.stream_uid).into_bytes())),
            persist_state: true,
            retain_state_history: false,
            expires_at: 0,
            state_tombstone: false,
        },
        _ => PublishPolicy::default(),
    }
}

pub(super) fn command_log_summary(content: &ApplicationContent) -> String {
    match content
        .command
        .as_ref()
        .and_then(|command| command.cmd.as_ref())
    {
        Some(Cmd::AddFeature(add)) => add.feature.as_ref().map_or_else(
            || "action=add kind=feature object=missing".to_owned(),
            |feature| {
                format!(
                    "action=add kind={} object={}",
                    feature_kind(&builder::expand_feature(feature.clone())),
                    short_id(&feature.uid)
                )
            },
        ),
        Some(Cmd::UpdateFeature(update)) => update.feature.as_ref().map_or_else(
            || "action=update kind=feature object=missing".to_owned(),
            |feature| {
                format!(
                    "action=update kind={} object={}",
                    feature_kind(&builder::expand_feature(feature.clone())),
                    short_id(&feature.uid)
                )
            },
        ),
        Some(Cmd::RemoveFeatures(remove)) => {
            format!("action=remove objects={}", remove.uids.len())
        }
        Some(Cmd::UpdatePli(update)) => update.location.as_ref().map_or_else(
            || "action=update kind=pli location=missing".to_owned(),
            |_| "action=update kind=pli".to_owned(),
        ),
        Some(Cmd::SendChatMessage(_)) => "action=send kind=chat".to_owned(),
        Some(Cmd::SendPicture(_)) => "action=send kind=picture".to_owned(),
        Some(Cmd::UpdateStream(_)) => "action=update kind=camera-stream".to_owned(),
        Some(Cmd::PublishCameraSignal(_)) => "action=send kind=iroh-offer".to_owned(),
        Some(Cmd::AddTask(_)) => "action=add kind=task".to_owned(),
        Some(Cmd::UpdateTask(_)) => "action=update kind=task".to_owned(),
        Some(Cmd::RemoveTask(_)) => "action=remove kind=task".to_owned(),
        Some(Cmd::UnshareTask(_)) => "action=unshare kind=task".to_owned(),
        Some(Cmd::SetGroupMemberRole(_)) => "action=update kind=group-role".to_owned(),
        Some(Cmd::MoveFeature(moved)) => {
            format!("action=move kind=feature object={}", short_id(&moved.uid))
        }
        None => "action=send kind=unknown".to_owned(),
    }
}

pub(super) fn command_object_id(content: &ApplicationContent, own_uid: &str) -> Option<String> {
    match content
        .command
        .as_ref()
        .and_then(|command| command.cmd.as_ref())
    {
        Some(Cmd::AddFeature(add)) => add.feature.as_ref().map(|feature| feature.uid.clone()),
        Some(Cmd::UpdateFeature(update)) => {
            update.feature.as_ref().map(|feature| feature.uid.clone())
        }
        Some(Cmd::MoveFeature(moved)) => Some(moved.uid.clone()),
        Some(Cmd::UpdatePli(_)) => Some(own_uid.to_owned()),
        Some(Cmd::RemoveFeatures(remove)) if remove.uids.len() == 1 => remove.uids.first().cloned(),
        _ => None,
    }
}

pub(super) fn prepare_local_restore(
    objects: Vec<MapObjectInfo>,
    store: &LocalMapStore,
    own_uid: &str,
) -> VecDeque<MapObjectInfo> {
    const RESTORE_PAGE_SIZE: usize = 100;
    let now = now_ts().seconds.max(0) as u64;
    let mut plis = Vec::new();
    let mut features = Vec::new();

    for mut info in objects {
        match &info.payload {
            MapObjectPayload::Pli(pli)
                if pli.uid != own_uid && PliFreshness::at(pli.ts, now) != PliFreshness::Expired =>
            {
                if info.created_at > info.updated_at {
                    info.created_at = info.updated_at;
                    store.upsert(info.clone());
                }
                plis.push(info);
            }
            MapObjectPayload::Feature(_) => features.push(info),
            MapObjectPayload::Pli(_) | MapObjectPayload::SelfMarker(_) => {
                store.remove(&info.object_id);
            }
        }
    }

    let mut ordered = VecDeque::with_capacity(plis.len() + features.len());
    let mut pli = plis.into_iter();
    let mut feature = features.into_iter();
    loop {
        let before = ordered.len();
        ordered.extend(pli.by_ref().take(RESTORE_PAGE_SIZE));
        ordered.extend(feature.by_ref().take(RESTORE_PAGE_SIZE));
        if ordered.len() == before {
            break;
        }
    }
    ordered
}
