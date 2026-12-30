//! Task records are independent of features and use the protected profile store.
mod arrival;
mod symbol;

use crate::{
    dispatcher::{DispatcherEvent, DispatcherHandle},
    envelope::random_object_id,
    felrax_message::{
        AddTask, MapTask, RemoveTask, UnshareTask, UpdateTask, command::Cmd, map_task::Location,
    },
    group::{GroupId, display_group_id},
    map::{InputEvent, MapStateHandle},
    profile::{LocalProfile, ProfileHandle},
};
pub(crate) use arrival::{ArrivalTracker, check_arrivals};
pub use arrival::{DEFAULT_ARRIVAL_DWELL_SECONDS, DEFAULT_ARRIVAL_RADIUS_METERS};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
pub use symbol::TaskSymbol;
use symbol::is_known_to_older_versions;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TaskStore {
    pub records: BTreeMap<String, TaskRecord>,
    removed: BTreeSet<String>,
    #[serde(default)]
    revoked: BTreeMap<String, BTreeMap<String, u64>>,
    #[serde(default)]
    group_revisions: BTreeMap<String, BTreeMap<String, u64>>,
    #[serde(skip)]
    pub generation: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskRecord {
    pub task: MapTask,
    pub groups: BTreeSet<String>,
    pub owner_plugin_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum Change {
    Create(MapTask),
    Update(MapTask),
    UpdateSharing(MapTask, BTreeSet<String>),
    Publish(String, u64),
    Remove(String, u64),
}

#[derive(Debug, Clone)]
pub struct Publication {
    pub groups: Vec<GroupId>,
    pub command: Cmd,
    pub hosted_change: Option<(Change, BTreeSet<String>)>,
}

fn revocation_key(owner: &str, uid: &str) -> String {
    format!("{}/{}", owner.len(), owner.to_owned() + uid)
}

fn validate(task: &MapTask) -> Result<(), &'static str> {
    if task.title.trim().is_empty() {
        return Err("Enter a task title");
    }
    if task.uid.is_empty()
        || task.uid.len() > 256
        || task.title.len() > 512
        || task.description.len() > 8192
        || [
            &task.assignee,
            &task.external_reference,
            &task.kind,
            &task.status,
            &task.destination_symbol,
            &task.assignee_feature_uid,
        ]
        .iter()
        .any(|s| s.len() > 1024)
    {
        return Err("Invalid task ID or task text too long");
    }
    if !task.destination_symbol.is_empty()
        && TaskSymbol::from_code(&task.destination_symbol).is_none()
        && crate::milgraphics::GraphicSidc::from_code(&task.destination_symbol)
            .is_none_or(|symbol| symbol.kind() != crate::milgraphics::GraphicKind::Point)
    {
        return Err("Choose a valid task symbol");
    }
    if !task.assignee_feature_uid.is_empty()
        && (task.assignee_feature_uid.trim().is_empty() || task.assignee_feature_uid.len() > 512)
    {
        return Err("Invalid assignee reference");
    }
    if !task.planned_speed_mps.is_finite() || !(0.0..=277.78).contains(&task.planned_speed_mps) {
        return Err("Invalid planned speed");
    }
    if task.arrival_radius_meters > 10_000 || task.arrival_dwell_seconds > 3_600 {
        return Err("Invalid arrival radius or dwell time");
    }
    match &task.location {
        Some(Location::Position(p))
            if !(-90.0..=90.0).contains(&p.lat) || !(-180.0..=180.0).contains(&p.lon) =>
        {
            Err("Invalid task coordinates")
        }
        Some(Location::FeatureUid(id)) if id.trim().is_empty() || id.len() > 512 => {
            Err("Invalid object reference")
        }
        _ => Ok(()),
    }
}

fn for_sending(mut task: MapTask) -> (MapTask, Option<String>) {
    let symbol = task.destination_symbol.clone();
    if !is_known_to_older_versions(&symbol) {
        task.destination_symbol.clear();
    }
    (task, Some(symbol))
}

fn restore_symbol(task: &mut MapTask, sent: Option<String>, known: Option<&str>) {
    if !task.destination_symbol.is_empty() {
        return;
    }
    let symbol = match &sent {
        Some(symbol) => Some(symbol.as_str()),
        None => known.filter(|symbol| !is_known_to_older_versions(symbol)),
    };
    if let Some(symbol) = symbol.filter(|symbol| TaskSymbol::from_code(symbol).is_some()) {
        task.destination_symbol = symbol.to_owned();
    }
}

pub fn apply(
    profile: &ProfileHandle,
    map: &MapStateHandle,
    dispatcher: &DispatcherHandle,
    mut change: Change,
    additional: &BTreeSet<String>,
    plugin: Option<&str>,
) -> Result<TaskRecord, &'static str> {
    if let Change::Update(task) | Change::UpdateSharing(task, _) = &mut change {
        let profile = profile.read();
        if let Some(old) = profile
            .tasks
            .records
            .get(&task.uid)
            .map(|record| &record.task)
            && (old.location != task.location
                || old.assignee_feature_uid != task.assignee_feature_uid
                || old.arrival_radius_meters != task.arrival_radius_meters
                || old.arrival_dwell_seconds != task.arrival_dwell_seconds
                || (old.status == "done" && task.status != "done"))
        {
            task.arrived_at = 0;
        }
    }
    if let Change::Create(task) | Change::Update(task) | Change::UpdateSharing(task, _) = &change
        && !task.destination_symbol.is_empty()
        && TaskSymbol::from_code(&task.destination_symbol).is_none()
        && (matches!(change, Change::Create(_))
            || profile
                .read()
                .tasks
                .records
                .get(&task.uid)
                .is_none_or(|old| old.task.destination_symbol != task.destination_symbol))
    {
        return Err("Choose a point symbol or a mission task");
    }
    // Existing references may be temporarily unavailable while offline.
    let (check_location, check_assignee) = match &change {
        Change::Create(_) => (true, true),
        Change::Update(task) | Change::UpdateSharing(task, _) => {
            let profile = profile.read();
            let previous = profile
                .tasks
                .records
                .get(&task.uid)
                .map(|record| &record.task);
            (
                previous.is_none_or(|old| old.location != task.location),
                previous.is_none_or(|old| old.assignee_feature_uid != task.assignee_feature_uid),
            )
        }
        _ => (false, false),
    };
    if check_location
        && let Change::Create(task) | Change::Update(task) | Change::UpdateSharing(task, _) =
            &change
        && let Some(Location::FeatureUid(id)) = &task.location
        && !map
            .read()
            .object_info
            .read()
            .get(id)
            .is_some_and(|info| info.position().is_some())
    {
        return Err("Referenced object unavailable. Choose another location.");
    }
    if check_assignee
        && let Change::Create(task) | Change::Update(task) | Change::UpdateSharing(task, _) =
            &change
        && !task.assignee_feature_uid.is_empty()
        && task.assignee_feature_uid != profile.read().identity.uid
        && !map
            .read()
            .object_info
            .read()
            .get(&task.assignee_feature_uid)
            .is_some_and(|info| info.position().is_some())
    {
        return Err("Assignee unavailable. Choose another object.");
    }
    let mut profile = profile.write();
    let me = profile.identity.uid.clone();
    let create = matches!(change, Change::Create(_));
    let remove = matches!(change, Change::Remove(..));
    let publish = matches!(change, Change::Publish(..));
    let original_change = change.clone();
    let desired_sharing = match &change {
        Change::UpdateSharing(_, groups) => Some(groups.clone()),
        _ => None,
    };
    let mut record = match change {
        Change::Create(mut task) => {
            if task.uid.is_empty() || plugin.is_some() {
                task.uid = random_object_id();
            } else if profile.tasks.records.contains_key(&task.uid)
                || profile.tasks.removed.contains(&task.uid)
            {
                return Err("Task ID already exists");
            }
            task.owner_uid = me.clone();
            task.revision = 0;
            TaskRecord {
                task,
                groups: BTreeSet::new(),
                owner_plugin_id: plugin.map(str::to_owned),
            }
        }
        other => {
            let (id, revision) = match &other {
                Change::Update(task) | Change::Create(task) | Change::UpdateSharing(task, _) => {
                    (&task.uid, task.revision)
                }
                Change::Remove(id, r) | Change::Publish(id, r) => (id, *r),
            };
            let mut record = profile
                .tasks
                .records
                .get(id)
                .cloned()
                .ok_or("Task unavailable")?;
            if revision != record.task.revision {
                return Err("Task changed. Reopen it before saving.");
            }
            if me != record.task.owner_uid
                && (remove
                    || publish
                    || desired_sharing.is_some()
                    || !additional.is_empty()
                    || record.groups.is_empty())
            {
                return Err("Only the owner can share or delete this task");
            }
            if let Change::Update(mut edited) | Change::UpdateSharing(mut edited, _) = other {
                edited.owner_uid = record.task.owner_uid;
                record.task = edited;
            }
            record
        }
    };
    let old_groups = record.groups.clone();
    if let Some(desired) = desired_sharing {
        record.groups = desired;
    }
    record.groups.extend(additional.iter().cloned());
    if record.task.owner_uid == me {
        record.groups.retain(|name| {
            !old_groups.contains(name)
                || profile
                    .groups
                    .entries
                    .values()
                    .any(|group| display_group_id(group.id) == *name)
        });
    }
    let removed_groups = old_groups
        .difference(&record.groups)
        .cloned()
        .collect::<Vec<_>>();
    let sendable = |name: &str| {
        let id = GroupId::from_str_radix(name, 16).map_err(|_| "Invalid group ID")?;
        if display_group_id(id) != name {
            return Err("Invalid group ID");
        }
        Ok(profile.groups.send_group(id).map(|_| id))
    };
    let mut unshare_ids = Vec::new();
    for name in &removed_groups {
        unshare_ids.extend(sendable(name)?);
    }
    let mut groups = Vec::new();
    for name in &record.groups {
        match sendable(name)? {
            Some(id) => groups.push(id),
            None if old_groups.contains(name) => {}
            None => return Err("Task group unavailable for sending"),
        }
    }
    if record.task.owner_uid != me && groups.is_empty() {
        return Err("Task group unavailable for sending");
    }
    let task = &mut record.task;
    task.editor_uid = me;
    task.revision = task
        .revision
        .checked_add(1)
        .ok_or("Task revision exhausted")?;
    validate(task)?;
    let uid = task.uid.clone();
    let command = if remove {
        Cmd::RemoveTask(RemoveTask {
            uid: uid.clone(),
            revision: task.revision,
        })
    } else if create || publish || !additional.is_empty() || old_groups != record.groups {
        let (task, symbol) = for_sending(task.clone());
        Cmd::AddTask(AddTask {
            task: Some(task),
            symbol,
        })
    } else {
        let (task, symbol) = for_sending(task.clone());
        Cmd::UpdateTask(UpdateTask {
            task: Some(task),
            symbol,
        })
    };
    // The controller reads the same profile lock before saving and sending.
    if !unshare_ids.is_empty()
        && !dispatcher.dispatch(DispatcherEvent::Input(InputEvent::Task(Box::new(
            Publication {
                groups: unshare_ids,
                command: Cmd::UnshareTask(UnshareTask {
                    uid: uid.clone(),
                    revision: task.revision,
                }),
                hosted_change: None,
            },
        ))))
    {
        return Err("Task service unavailable");
    }
    let hosted_change = match original_change {
        Change::Create(mut original) => {
            original.uid = uid.clone();
            Change::Create(original)
        }
        other => other,
    };
    if !dispatcher.dispatch(DispatcherEvent::Input(InputEvent::Task(Box::new(
        Publication {
            groups,
            command,
            hosted_change: Some((hosted_change, additional.clone())),
        },
    )))) {
        return Err("Task service unavailable");
    }
    let store = &mut profile.tasks;
    for group in removed_groups {
        store
            .revoked
            .entry(revocation_key(&task.owner_uid, &uid))
            .or_default()
            .insert(group, task.revision);
    }
    if remove {
        store.records.remove(&uid);
        store.removed.insert(uid);
    } else {
        store.records.insert(uid, record.clone());
    }
    store.generation = store.generation.wrapping_add(1);
    Ok(record)
}

pub(crate) fn receive(profile: &mut LocalProfile, cmd: Cmd, group: GroupId, sender: &str) -> bool {
    let group = display_group_id(group);
    let store = &mut profile.tasks;
    let (mut task, symbol) = match cmd {
        Cmd::UnshareTask(unshare) => {
            if unshare.uid.is_empty() || unshare.uid.len() > 256 || unshare.revision == 0 {
                return false;
            }
            let key = revocation_key(sender, &unshare.uid);
            let Some(record) = store.records.get(&unshare.uid) else {
                let revision = store
                    .revoked
                    .entry(key)
                    .or_default()
                    .entry(group)
                    .or_default();
                if unshare.revision <= *revision {
                    return false;
                }
                *revision = unshare.revision;
                store.generation = store.generation.wrapping_add(1);
                return true;
            };
            if record.task.owner_uid != sender || !record.groups.contains(&group) {
                return false;
            }
            let previous = store
                .group_revisions
                .get(&unshare.uid)
                .and_then(|versions| versions.get(&group))
                .copied()
                .unwrap_or(record.task.revision);
            if unshare.revision <= previous {
                return false;
            }
            store
                .revoked
                .entry(key)
                .or_default()
                .insert(group.clone(), unshare.revision);
            store
                .group_revisions
                .entry(unshare.uid.clone())
                .or_default()
                .insert(group.clone(), unshare.revision);
            let record = store
                .records
                .get_mut(&unshare.uid)
                .expect("record checked above");
            record.groups.remove(&group);
            if record.groups.is_empty() {
                store.records.remove(&unshare.uid);
            }
            store.generation = store.generation.wrapping_add(1);
            return true;
        }
        Cmd::RemoveTask(rem) => {
            if let Some(record) = store.records.get(&rem.uid)
                && record.task.owner_uid == sender
                && record.groups.contains(&group)
                && rem.revision >= record.task.revision
            {
                store.records.remove(&rem.uid);
                store.removed.insert(rem.uid);
                store.generation = store.generation.wrapping_add(1);
                return true;
            }
            return false;
        }
        Cmd::AddTask(AddTask {
            task: Some(task),
            symbol,
        }) if task.owner_uid == sender => (task, symbol),
        Cmd::UpdateTask(UpdateTask {
            task: Some(task),
            symbol,
        }) => (task, symbol),
        _ => return false,
    };
    let known = store
        .records
        .get(&task.uid)
        .map(|record| record.task.destination_symbol.as_str());
    restore_symbol(&mut task, symbol, known);
    if task.editor_uid != sender
        || task.revision == 0
        || validate(&task).is_err()
        || store.removed.contains(&task.uid)
    {
        return false;
    }
    if store
        .revoked
        .get(&revocation_key(&task.owner_uid, &task.uid))
        .and_then(|versions| versions.get(&group))
        .is_some_and(|revision| task.revision <= *revision)
    {
        return false;
    }
    if store
        .group_revisions
        .get(&task.uid)
        .and_then(|versions| versions.get(&group))
        .is_some_and(|revision| task.revision < *revision)
    {
        return false;
    }
    let uid = task.uid.clone();
    let revision = task.revision;
    let group_key = group.clone();
    if let Some(record) = store.records.get_mut(&task.uid) {
        if record.task.owner_uid != task.owner_uid
            || (!record.groups.contains(&group) && sender != task.owner_uid)
        {
            return false;
        }
        let added = record.groups.insert(group);
        if (task.revision, &task.editor_uid) > (record.task.revision, &record.task.editor_uid) {
            record.task = task;
        } else if !added {
            return false;
        }
    } else {
        if sender != task.owner_uid || sender == profile.identity.uid {
            return false;
        }
        store.records.insert(
            task.uid.clone(),
            TaskRecord {
                task,
                groups: BTreeSet::from([group]),
                owner_plugin_id: None,
            },
        );
    }
    store
        .group_revisions
        .entry(uid)
        .or_default()
        .insert(group_key, revision);
    store.generation = store.generation.wrapping_add(1);
    true
}

pub(crate) fn relay(
    profile: &LocalProfile,
    uid: &str,
    source: GroupId,
) -> Option<(Vec<GroupId>, Cmd)> {
    let own_uid = &profile.identity.uid;
    let record = profile.tasks.records.get(uid)?;
    if record.task.owner_uid != *own_uid || record.task.editor_uid == *own_uid {
        return None;
    }
    let groups = profile
        .groups
        .active_send_groups()
        .into_iter()
        .filter(|id| *id != source && record.groups.contains(&display_group_id(*id)))
        .collect::<Vec<_>>();
    if groups.is_empty() {
        return None;
    }
    let task = MapTask {
        editor_uid: own_uid.clone(),
        ..record.task.clone()
    };
    let (task, symbol) = for_sending(task);
    Some((
        groups,
        Cmd::UpdateTask(UpdateTask {
            task: Some(task),
            symbol,
        }),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::felrax_message::Point;

    #[test]
    fn self_assignment_survives_deleting_an_earlier_task_without_a_location_fix() {
        use parking_lot::RwLock;
        use std::sync::Arc;

        let profile = Arc::new(RwLock::new(LocalProfile::default()));
        let map: MapStateHandle = Default::default();
        let (dispatcher, _events) = DispatcherHandle::recording();
        let task = MapTask {
            title: "Inspection".into(),
            assignee_feature_uid: profile.read().identity.uid.clone(),
            location: Some(Location::Position(Point {
                lat: 59.4,
                lon: 24.7,
            })),
            ..Default::default()
        };
        let groups = BTreeSet::new();
        let first = apply(
            &profile,
            &map,
            &dispatcher,
            Change::Create(task.clone()),
            &groups,
            None,
        )
        .unwrap();
        apply(
            &profile,
            &map,
            &dispatcher,
            Change::Remove(first.task.uid.clone(), first.task.revision),
            &groups,
            None,
        )
        .unwrap();
        let second = apply(
            &profile,
            &map,
            &dispatcher,
            Change::Create(task),
            &groups,
            None,
        )
        .unwrap();
        assert_ne!(first.task.uid, second.task.uid);
        assert_eq!(
            first.task.assignee_feature_uid,
            second.task.assignee_feature_uid
        );
    }

    fn task(revision: u64) -> MapTask {
        MapTask {
            uid: "task-1".into(),
            title: "Survey".into(),
            owner_uid: "remote".into(),
            editor_uid: "remote".into(),
            revision,
            destination_symbol: "FELRAX:SURVEY".into(),
            ..Default::default()
        }
    }

    #[test]
    fn validates_symbols_and_coordinates() {
        let mut task = task(1);
        assert!(validate(&task).is_ok());
        task.destination_symbol = "TG:Breach".into();
        assert!(validate(&task).is_ok());
        task.destination_symbol = "130325000013010000000000000000".into();
        assert!(validate(&task).is_ok());
        task.destination_symbol = "TG:PhaseLine".into();
        assert!(validate(&task).is_err());
        task.destination_symbol = "unknown".into();
        assert!(validate(&task).is_err());
        task.destination_symbol.clear();
        task.location = Some(Location::Position(Point {
            lat: f64::NAN,
            lon: 0.,
        }));
        assert!(validate(&task).is_err());
        task.location = Some(Location::FeatureUid(String::new()));
        assert!(validate(&task).is_err());
    }

    #[test]
    fn unsharing_is_scoped_and_replays_cannot_restore_it() {
        let mut profile = LocalProfile::default();
        let add = |revision| {
            Cmd::AddTask(AddTask {
                task: Some(task(revision)),
                symbol: None,
            })
        };
        let unshare = |revision| {
            Cmd::UnshareTask(UnshareTask {
                uid: "task-1".into(),
                revision,
            })
        };
        assert!(receive(&mut profile, add(1), 1, "remote"));
        assert!(receive(&mut profile, add(2), 2, "remote"));
        assert!(!receive(&mut profile, unshare(3), 1, "other"));
        assert!(receive(&mut profile, unshare(3), 1, "remote"));
        assert!(!receive(&mut profile, add(1), 1, "remote"));
        assert_eq!(profile.tasks.records["task-1"].groups.len(), 1);
        assert!(receive(&mut profile, unshare(4), 2, "remote"));
        assert!(!profile.tasks.records.contains_key("task-1"));
        assert!(!receive(&mut profile, add(2), 2, "remote"));
        assert!(receive(&mut profile, add(5), 1, "remote"));
    }

    #[test]
    fn unshare_before_initial_delivery_rejects_stale_add() {
        let mut profile = LocalProfile::default();
        let unshare = Cmd::UnshareTask(UnshareTask {
            uid: "task-1".into(),
            revision: 3,
        });
        assert!(receive(&mut profile, unshare, 1, "remote"));
        assert!(!receive(
            &mut profile,
            Cmd::AddTask(AddTask {
                task: Some(task(1)),
                symbol: None,
            }),
            1,
            "remote"
        ));
        assert!(receive(
            &mut profile,
            Cmd::AddTask(AddTask {
                task: Some(task(4)),
                symbol: None,
            }),
            1,
            "remote"
        ));
    }

    #[test]
    fn hosted_change_survives_json_round_trip() {
        let change = Change::UpdateSharing(task(2), BTreeSet::from(["1".into()]));
        let json = serde_json::to_string(&change).unwrap();
        let decoded: Change = serde_json::from_str(&json).unwrap();
        assert!(matches!(decoded, Change::UpdateSharing(t, groups)
            if t.uid == "task-1" && groups.contains("1")));
    }

    #[test]
    fn owner_can_still_change_a_task_after_leaving_one_of_its_groups() {
        use crate::group::Group;
        use parking_lot::RwLock;
        use std::sync::Arc;

        let profile = Arc::new(RwLock::new(LocalProfile::default()));
        let map: MapStateHandle = Default::default();
        let (dispatcher, events) = DispatcherHandle::recording();
        let ids = ["Alpha", "Bravo", "Charlie"].map(|name| {
            let mut profile = profile.write();
            let group = Group::new(name, &profile.identity);
            let id = group.id;
            profile.groups.entries.insert(name.into(), group);
            id
        });
        let names = ids.map(display_group_id);
        let change = |change, groups: &BTreeSet<String>| {
            apply(&profile, &map, &dispatcher, change, groups, None)
        };
        let created = change(
            Change::Create(MapTask {
                title: "Survey".into(),
                ..Default::default()
            }),
            &names.iter().cloned().collect(),
        )
        .unwrap();
        {
            let mut profile = profile.write();
            profile.groups.remove("Bravo");
            profile.groups.entries.get_mut("Charlie").unwrap().enabled = false;
        }
        let mut task = created.task.clone();
        task.status = "done".into();
        let updated = change(Change::Update(task), &BTreeSet::new()).unwrap();
        assert_eq!(
            updated.groups,
            BTreeSet::from([names[0].clone(), names[2].clone()])
        );
        assert!(
            change(
                Change::Publish(updated.task.uid.clone(), updated.task.revision),
                &BTreeSet::from([names[1].clone()]),
            )
            .is_err()
        );
        change(
            Change::Remove(updated.task.uid, updated.task.revision),
            &BTreeSet::new(),
        )
        .unwrap();
        let sent = events
            .try_iter()
            .map(|event| match event {
                DispatcherEvent::Input(InputEvent::Task(publication)) => publication.groups.len(),
                _ => panic!("expected a task publication"),
            })
            .collect::<Vec<_>>();
        assert_eq!(sent, [3, 1, 1]);
    }

    #[test]
    fn owner_passes_member_edits_to_the_other_groups() {
        use crate::group::Group;

        let mut owner = LocalProfile::default();
        let ids = ["Alpha", "Bravo"].map(|name| {
            let group = Group::new(name, &owner.identity);
            let id = group.id;
            owner.groups.entries.insert(name.into(), group);
            id
        });
        let own_uid = owner.identity.uid.clone();
        let shared = MapTask {
            owner_uid: own_uid.clone(),
            editor_uid: own_uid.clone(),
            ..task(1)
        };
        owner.tasks.records.insert(
            shared.uid.clone(),
            TaskRecord {
                task: shared.clone(),
                groups: ids.map(display_group_id).into(),
                owner_plugin_id: None,
            },
        );
        assert!(relay(&owner, "task-1", ids[0]).is_none());
        let done = MapTask {
            editor_uid: "member".into(),
            revision: 2,
            status: "done".into(),
            ..shared.clone()
        };
        let update = Cmd::UpdateTask(UpdateTask {
            task: Some(done),
            symbol: None,
        });
        assert!(receive(&mut owner, update.clone(), ids[0], "member"));
        assert!(!receive(&mut owner, update, ids[0], "member"));
        let (groups, command) = relay(&owner, "task-1", ids[0]).unwrap();
        assert_eq!(groups, [ids[1]]);

        let mut member = LocalProfile::default();
        let add = Cmd::AddTask(AddTask {
            task: Some(shared),
            symbol: None,
        });
        assert!(receive(&mut member, add, ids[1], &own_uid));
        assert!(receive(&mut member, command, ids[1], &own_uid));
        assert_eq!(member.tasks.records["task-1"].task.status, "done");
        assert!(relay(&member, "task-1", ids[1]).is_none());
    }

    const ACTION_POINT: &str = "130325000013010000000000000000";

    fn own_store_with(symbol: &str) -> (LocalProfile, MapTask) {
        let mut member = LocalProfile::default();
        let (task, symbol) = for_sending(MapTask {
            destination_symbol: symbol.into(),
            ..task(1)
        });
        let sent = task.clone();
        let add = Cmd::AddTask(AddTask {
            task: Some(task),
            symbol,
        });
        assert!(receive(&mut member, add, 1, "remote"));
        (member, sent)
    }

    fn stored_symbol(profile: &LocalProfile) -> &str {
        &profile.tasks.records["task-1"].task.destination_symbol
    }

    #[test]
    fn new_symbols_reach_teammates_without_blocking_older_versions() {
        for symbol in TaskSymbol::all() {
            let code = symbol.code();
            let (member, sent) = own_store_with(&code);
            assert_eq!(stored_symbol(&member), code);
            let old_field = &sent.destination_symbol;
            assert!(old_field.is_empty() || is_known_to_older_versions(old_field));
        }
        assert_eq!(own_store_with(ACTION_POINT).1.destination_symbol, "");
        assert_eq!(own_store_with("TG:Capture").1.destination_symbol, "");
        for code in ["", "TG:Breach", "TG:Control", "FELRAX:SURVEY"] {
            assert_eq!(own_store_with(code).1.destination_symbol, code);
        }
    }

    #[test]
    fn an_update_from_an_older_version_keeps_the_new_symbol() {
        let update = |symbol: &str, sent: Option<&str>| {
            Cmd::UpdateTask(UpdateTask {
                task: Some(MapTask {
                    destination_symbol: symbol.into(),
                    editor_uid: "older".into(),
                    status: "done".into(),
                    ..task(2)
                }),
                symbol: sent.map(str::to_owned),
            })
        };
        for (first, field, sent, expected) in [
            (ACTION_POINT, "", None, ACTION_POINT),
            (ACTION_POINT, "TG:Breach", None, "TG:Breach"),
            (ACTION_POINT, "", Some(""), ""),
            (ACTION_POINT, "", Some("a future symbol"), ""),
            ("TG:Breach", "", None, ""),
        ] {
            let (mut member, _) = own_store_with(first);
            assert!(receive(&mut member, update(field, sent), 1, "older"));
            assert_eq!(member.tasks.records["task-1"].task.status, "done");
            assert_eq!(stored_symbol(&member), expected, "{first} {field} {sent:?}");
        }
    }
}
