use super::*;

pub(super) fn command_publish_policy(
    content: &ApplicationContent,
    group_id: GroupId,
) -> PublishPolicy {
    let Some(cmd) = content
        .command
        .as_ref()
        .and_then(|command| command.cmd.as_ref())
    else {
        return PublishPolicy::default();
    };
    let group = group::encode_group_id(group_id);
    match cmd {
        Cmd::UpdatePli(update) => PublishPolicy {
            coalesce_key: Some((group, b"pli".to_vec())),
            expires_at: update
                .location
                .as_ref()
                .map_or(content.sent_at, |location| location.ts)
                .saturating_add(180),
        },
        Cmd::MoveFeature(moved) => PublishPolicy {
            coalesce_key: Some((group, format!("move:{}", moved.uid).into_bytes())),
            expires_at: content.sent_at.saturating_add(10 * 60),
        },
        Cmd::PublishWebrtcSignal(signal) => PublishPolicy {
            coalesce_key: signal.signal.as_ref().map(|signal| {
                (
                    group,
                    format!("webrtc:{}:{}", signal.from_uid, signal.to_uid).into_bytes(),
                )
            }),
            expires_at: content.sent_at.saturating_add(60),
        },
        Cmd::UpdateStream(stream) => PublishPolicy {
            coalesce_key: stream
                .stream
                .as_ref()
                .map(|stream| (group, format!("stream:{}", stream.stream_uid).into_bytes())),
            expires_at: 0,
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
        Some(Cmd::PublishWebrtcSignal(_)) => "action=send kind=webrtc-signal".to_owned(),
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

    for info in objects {
        match &info.payload {
            MapObjectPayload::Pli(pli)
                if pli.uid != own_uid && PliFreshness::at(pli.ts, now) != PliFreshness::Expired =>
            {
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
