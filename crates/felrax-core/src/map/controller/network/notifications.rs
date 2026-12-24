use crate::{
    felrax_message::Feature,
    group::GroupId,
    notifications::{NotificationEvent, NotificationKind},
    profile::ProfileHandle,
};

pub(super) fn group_member_callsign(
    profile: &ProfileHandle,
    group_id: GroupId,
    device_id: &str,
) -> Option<String> {
    profile.try_read().and_then(|profile| {
        profile
            .groups
            .entries
            .values()
            .find(|group| group.id == group_id)
            .and_then(|group| group.members.get(device_id))
            .map(|member| member.display_name.trim().to_owned())
            .filter(|callsign| !callsign.is_empty())
    })
}

pub(super) fn map_feature_notification(
    message_id: &str,
    action: &str,
    feature: &Feature,
    group_name: &str,
    sender_callsign: &str,
    created_at: u64,
) -> NotificationEvent {
    let (description, detail) = map_feature_description(feature);
    let verb = action_lower(action);
    let preposition = if action == "New" { "to" } else { "in" };
    let mut object = notification_object_noun(&description);
    if let Some(detail) = detail {
        object.push(' ');
        object.push_str(&detail);
    }
    NotificationEvent {
        id: format!("map-object:{message_id}"),
        kind: NotificationKind::MapObject,
        title: format!("{action} {description}"),
        body: format!("{sender_callsign} {verb} {object} {preposition} {group_name}"),
        created_at,
    }
}

pub(super) fn notification_object_noun(description: &str) -> String {
    let article = if matches!(description, "icon" | "image" | "ellipse") {
        "an"
    } else {
        "a"
    };
    format!("{article} {description}")
}

pub(super) fn action_lower(action: &str) -> &'static str {
    match action {
        "New" => "added",
        "Updated" => "updated",
        _ => "changed",
    }
}

pub(super) fn map_feature_description(feature: &Feature) -> (String, Option<String>) {
    use crate::felrax_message::{drawing, feature::Geom};

    match feature.geom.as_ref() {
        Some(Geom::Dot(_)) => ("marker".to_owned(), None),
        Some(Geom::Rectangle(_)) => ("rectangle".to_owned(), None),
        Some(Geom::Circle(_)) => ("circle".to_owned(), None),
        Some(Geom::Text(text)) => (
            "text label".to_owned(),
            nonempty_notification_detail(&text.value),
        ),
        Some(Geom::Milsymbol(symbol)) => (
            "MIL symbol".to_owned(),
            symbol
                .text_fields
                .get("unique_designation")
                .and_then(|value| nonempty_notification_detail(value)),
        ),
        Some(Geom::Milgraphic(_)) => ("MIL graphic".to_owned(), None),
        Some(Geom::PhosphorIcon(icon)) => (
            "icon".to_owned(),
            nonempty_notification_detail(if icon.label.trim().is_empty() {
                &icon.name
            } else {
                &icon.label
            }),
        ),
        Some(Geom::Image(image)) => (
            "image".to_owned(),
            nonempty_notification_detail(&image.title),
        ),
        Some(Geom::Drawing(drawing_feature)) => {
            let kind = match drawing::Kind::try_from(drawing_feature.kind).ok() {
                Some(drawing::Kind::Ellipse) => "ellipse",
                Some(drawing::Kind::Shape) => "shape",
                Some(drawing::Kind::Freehand) => "freehand drawing",
                Some(drawing::Kind::Line) => "line",
                _ => "drawing",
            };
            (kind.to_owned(), None)
        }
        None => ("map object".to_owned(), None),
    }
}

pub(super) fn nonempty_notification_detail(value: &str) -> Option<String> {
    let value = value.split_whitespace().collect::<Vec<_>>().join(" ");
    if value.is_empty() {
        return None;
    }
    let mut chars = value.chars();
    let detail = chars.by_ref().take(100).collect::<String>();
    Some(if chars.next().is_some() {
        format!("\"{detail}...\"")
    } else {
        format!("\"{detail}\"")
    })
}
