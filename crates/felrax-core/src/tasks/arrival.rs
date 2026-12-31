//! Arrival detection for tasks owned by or assigned to this profile.

use super::{Change, apply};
use crate::{
    dispatcher::DispatcherHandle,
    felrax_message::{MapTask, map_task::Location},
    map::{MapObjectInfo, MapObjectInfoStore, MapObjectPayload, MapStateHandle},
    platform::location::GpsLocation,
    profile::ProfileHandle,
};
use std::collections::{BTreeSet, HashMap};

pub const DEFAULT_ARRIVAL_RADIUS_METERS: u32 = 25;
pub const DEFAULT_ARRIVAL_DWELL_SECONDS: u32 = 15;
const MAX_REPORT_AGE_SECONDS: u64 = 60;
const MAX_CLOCK_SKEW_SECONDS: u64 = 5;

#[derive(Debug, Clone, Copy)]
struct Sample {
    position: (f64, f64),
    timestamp: u64,
    accuracy: Option<f64>,
}

#[derive(Debug)]
struct Inside {
    revision: u64,
    first: u64,
    last: u64,
}

#[derive(Debug, Default)]
pub(crate) struct ArrivalTracker {
    inside: HashMap<String, Inside>,
}

pub(crate) fn radius_meters(task: &MapTask) -> u32 {
    if task.arrival_radius_meters == 0 {
        DEFAULT_ARRIVAL_RADIUS_METERS
    } else {
        task.arrival_radius_meters
    }
}

pub(crate) fn dwell_seconds(task: &MapTask) -> u32 {
    if task.arrival_dwell_seconds == 0 {
        DEFAULT_ARRIVAL_DWELL_SECONDS
    } else {
        task.arrival_dwell_seconds
    }
}

fn valid_position((lat, lon): (f64, f64)) -> bool {
    (-90.0..=90.0).contains(&lat) && (-180.0..=180.0).contains(&lon)
}

fn fresh(timestamp: u64, now: u64) -> bool {
    timestamp != 0
        && timestamp <= now.saturating_add(MAX_CLOCK_SKEW_SECONDS)
        && now.saturating_sub(timestamp) <= MAX_REPORT_AGE_SECONDS
}

fn distance_meters(a: (f64, f64), b: (f64, f64)) -> f64 {
    let (lat_a, lat_b) = (a.0.to_radians(), b.0.to_radians());
    let dlat = lat_b - lat_a;
    let dlon = (b.1 - a.1).to_radians();
    let h = ((dlat / 2.0).sin().powi(2) + lat_a.cos() * lat_b.cos() * (dlon / 2.0).sin().powi(2))
        .clamp(0.0, 1.0);
    12_742_000.0 * h.sqrt().asin()
}

impl ArrivalTracker {
    // Only distinct, fresh reports can establish the dwell interval.
    fn observe(
        &mut self,
        task: &MapTask,
        sample: Option<Sample>,
        destination: Option<(f64, f64)>,
        now: u64,
    ) -> bool {
        let radius = radius_meters(task) as f64;
        let inside = sample.zip(destination).filter(|(sample, destination)| {
            valid_position(sample.position)
                && valid_position(*destination)
                && fresh(sample.timestamp, now)
                && sample.accuracy.is_none_or(|accuracy| {
                    accuracy.is_finite() && accuracy >= 0.0 && accuracy <= radius
                })
                && distance_meters(sample.position, *destination) <= radius
        });
        let Some((sample, _)) = inside else {
            self.inside.remove(&task.uid);
            return false;
        };

        let entry = self.inside.entry(task.uid.clone()).or_insert(Inside {
            revision: task.revision,
            first: sample.timestamp,
            last: sample.timestamp,
        });
        if entry.revision != task.revision
            || sample.timestamp < entry.last
            || sample.timestamp.saturating_sub(entry.last) > MAX_REPORT_AGE_SECONDS
        {
            *entry = Inside {
                revision: task.revision,
                first: sample.timestamp,
                last: sample.timestamp,
            };
        }
        entry.last = entry.last.max(sample.timestamp);
        entry.last.saturating_sub(entry.first) >= u64::from(dwell_seconds(task))
    }
}

fn object_sample(info: &MapObjectInfo, now: u64) -> Option<Sample> {
    let position = info.position()?;
    let (timestamp, accuracy) = match &info.payload {
        MapObjectPayload::Pli(pli) | MapObjectPayload::SelfMarker(pli) => {
            if !fresh(info.last_report_at(), now) {
                return None;
            }
            (pli.ts, pli.accuracy_m)
        }
        // A map feature has a persistent position until it is moved or removed.
        MapObjectPayload::Feature(_) => (now, None),
    };
    Some(Sample {
        position,
        timestamp,
        accuracy,
    })
}

fn local_sample(gps: &GpsLocation) -> Sample {
    Sample {
        position: (gps.latitude, gps.longitude),
        timestamp: gps.timestamp,
        accuracy: (gps.accuracy.is_finite() && gps.accuracy > 0.0).then_some(gps.accuracy),
    }
}

fn destination_position(
    task: &MapTask,
    objects: &MapObjectInfoStore,
    now: u64,
) -> Option<(f64, f64)> {
    match task.location.as_ref()? {
        Location::Position(point) => Some((point.lat, point.lon)),
        Location::FeatureUid(uid) => {
            let object = objects.get(uid)?;
            match &object.payload {
                MapObjectPayload::Pli(_) | MapObjectPayload::SelfMarker(_) => {
                    let sample = object_sample(object, now)?;
                    fresh(sample.timestamp, now).then_some(sample.position)
                }
                MapObjectPayload::Feature(_) => object.position(),
            }
        }
    }
}

/// The owner or the assigned device records arrival and publishes the update.
/// Other clients display the received state. Hosted views delegate to their host.
pub(crate) fn check_arrivals(
    profile: &ProfileHandle,
    map: &MapStateHandle,
    dispatcher: &DispatcherHandle,
    tracker: &mut ArrivalTracker,
    now: u64,
) -> bool {
    let (tasks, own_uid) = {
        let profile = profile.read();
        let uid = profile.identity.uid.clone();
        let tasks = profile
            .tasks
            .records
            .values()
            .filter(|record| {
                (record.task.owner_uid == uid
                    || (record.task.assignee_feature_uid == uid && !record.groups.is_empty()))
                    && matches!(record.task.status.as_str(), "" | "open" | "in_progress")
                    && record.task.arrived_at == 0
                    && !record.task.assignee_feature_uid.is_empty()
            })
            .map(|record| record.task.clone())
            .collect::<Vec<_>>();
        (tasks, uid)
    };
    let active = tasks
        .iter()
        .map(|task| task.uid.as_str())
        .collect::<BTreeSet<_>>();
    tracker
        .inside
        .retain(|uid, _| active.contains(uid.as_str()));
    if tasks.is_empty() {
        return false;
    }

    let ready = {
        let state = map.read();
        let gps = state.current_gps.read().clone();
        let objects = state.object_info.read();
        tasks
            .iter()
            .filter_map(|task| {
                let sample = objects
                    .get(&task.assignee_feature_uid)
                    .and_then(|object| object_sample(object, now))
                    .or_else(|| {
                        (task.assignee_feature_uid == own_uid)
                            .then(|| gps.as_ref().map(local_sample))
                            .flatten()
                    });
                let destination = destination_position(task, &objects, now);
                tracker
                    .observe(task, sample, destination, now)
                    .then(|| (task.clone(), sample.unwrap().timestamp))
            })
            .collect::<Vec<_>>()
    };

    let mut changed = false;
    for (mut task, timestamp) in ready {
        task.arrived_at = timestamp;
        if task.auto_complete_on_arrival {
            task.status = "done".into();
        }
        match apply(
            profile,
            map,
            dispatcher,
            Change::Update(task),
            &BTreeSet::new(),
            None,
        ) {
            Ok(_) => changed = true,
            Err(error) => log::debug!("Unable to record task arrival: {error}"),
        }
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        felrax_message::{Pli, Point},
        profile::LocalProfile,
    };
    use parking_lot::RwLock;
    use std::sync::Arc;

    fn task() -> MapTask {
        MapTask {
            uid: "task".into(),
            revision: 1,
            title: "Inspection".into(),
            location: Some(Location::Position(Point {
                lat: 59.4,
                lon: 24.7,
            })),
            ..Default::default()
        }
    }

    fn sample(timestamp: u64) -> Sample {
        Sample {
            position: (59.4, 24.7),
            timestamp,
            accuracy: Some(5.0),
        }
    }

    #[test]
    fn requires_distinct_fresh_reports_and_resets_on_exit() {
        let mut tracker = ArrivalTracker::default();
        let task = task();
        let destination = Some((59.4, 24.7));
        assert!(!tracker.observe(&task, Some(sample(100)), destination, 100));
        assert!(!tracker.observe(&task, Some(sample(100)), destination, 115));
        let outside = Sample {
            position: (59.41, 24.7),
            ..sample(116)
        };
        assert!(!tracker.observe(&task, Some(outside), destination, 116));
        assert!(!tracker.observe(&task, Some(sample(120)), destination, 120));
        assert!(!tracker.observe(&task, Some(sample(134)), destination, 134));
        assert!(tracker.observe(&task, Some(sample(135)), destination, 135));
    }

    #[test]
    fn rejects_stale_inaccurate_and_future_reports() {
        let mut tracker = ArrivalTracker::default();
        let task = task();
        let destination = Some((59.4, 24.7));
        assert!(!tracker.observe(&task, Some(sample(100)), destination, 100));
        assert!(!tracker.observe(&task, Some(sample(100)), destination, 161));
        assert!(!tracker.observe(
            &task,
            Some(Sample {
                accuracy: Some(100.0),
                ..sample(162)
            }),
            destination,
            162
        ));
        assert!(!tracker.observe(&task, Some(sample(180)), destination, 163));
        assert!(!tracker.observe(&task, Some(sample(164)), destination, 164));
        assert!(tracker.observe(&task, Some(sample(179)), destination, 179));
    }

    #[test]
    fn changing_task_revision_restarts_dwell() {
        let mut tracker = ArrivalTracker::default();
        let mut task = task();
        let destination = Some((59.4, 24.7));
        assert!(!tracker.observe(&task, Some(sample(100)), destination, 100));
        task.revision += 1;
        assert!(!tracker.observe(&task, Some(sample(115)), destination, 115));
        assert!(tracker.observe(&task, Some(sample(130)), destination, 130));
    }

    #[test]
    fn records_arrival_and_only_completes_when_enabled() {
        for auto_complete in [false, true] {
            let profile = Arc::new(RwLock::new(LocalProfile::default()));
            let map: MapStateHandle = Default::default();
            let (dispatcher, _events) = DispatcherHandle::recording();
            let uid = profile.read().identity.uid.clone();
            let task = MapTask {
                assignee_feature_uid: uid.clone(),
                auto_complete_on_arrival: auto_complete,
                status: "open".into(),
                ..task()
            };
            let record = apply(
                &profile,
                &map,
                &dispatcher,
                Change::Create(task),
                &BTreeSet::new(),
                None,
            )
            .unwrap();
            let mut tracker = ArrivalTracker::default();
            for timestamp in [100, 115] {
                let pli = Pli {
                    uid: uid.clone(),
                    pos: Some(Point {
                        lat: 59.4,
                        lon: 24.7,
                    }),
                    ts: timestamp,
                    ..Default::default()
                };
                map.read()
                    .object_info
                    .write()
                    .upsert(MapObjectInfo::self_marker(
                        pli,
                        timestamp,
                        uid.clone(),
                        Vec::new(),
                        0,
                    ));
                assert_eq!(
                    check_arrivals(&profile, &map, &dispatcher, &mut tracker, timestamp),
                    timestamp == 115
                );
            }
            let profile = profile.read();
            let task = &profile.tasks.records[&record.task.uid].task;
            assert_eq!(task.arrived_at, 115);
            assert_eq!(task.status, if auto_complete { "done" } else { "open" });
        }
    }

    #[test]
    fn assigned_device_records_and_publishes_shared_arrival() {
        use crate::{
            dispatcher::DispatcherEvent,
            felrax_message::{AddTask, command::Cmd},
            group::{Group, display_group_id},
            map::InputEvent,
            tasks::receive,
        };

        let profile = Arc::new(RwLock::new(LocalProfile::default()));
        let map: MapStateHandle = Default::default();
        let (dispatcher, events) = DispatcherHandle::recording();
        let (uid, group_id) = {
            let mut profile = profile.write();
            let group = Group::new("Team", &profile.identity);
            let id = group.id;
            profile.groups.entries.insert(group.name.clone(), group);
            (profile.identity.uid.clone(), id)
        };
        let task = MapTask {
            owner_uid: "remote-owner".into(),
            editor_uid: "remote-owner".into(),
            assignee_feature_uid: uid.clone(),
            auto_complete_on_arrival: true,
            ..task()
        };
        assert!(receive(
            &mut profile.write(),
            Cmd::AddTask(AddTask {
                task: Some(task),
                symbol: None,
            }),
            group_id,
            "remote-owner",
        ));
        let mut tracker = ArrivalTracker::default();
        for timestamp in [100, 115] {
            let pli = Pli {
                uid: uid.clone(),
                pos: Some(Point {
                    lat: 59.4,
                    lon: 24.7,
                }),
                ts: timestamp,
                ..Default::default()
            };
            map.read()
                .object_info
                .write()
                .upsert(MapObjectInfo::self_marker(
                    pli,
                    timestamp,
                    uid.clone(),
                    Vec::new(),
                    0,
                ));
            assert_eq!(
                check_arrivals(&profile, &map, &dispatcher, &mut tracker, timestamp),
                timestamp == 115
            );
        }
        let DispatcherEvent::Input(InputEvent::Task(publication)) = events.try_recv().unwrap()
        else {
            panic!("expected a task publication");
        };
        assert_eq!(publication.groups, vec![group_id]);
        assert_eq!(
            display_group_id(group_id),
            *profile.read().tasks.records["task"].groups.first().unwrap()
        );
        let Cmd::UpdateTask(update) = publication.command else {
            panic!("expected an update")
        };
        let task = update.task.unwrap();
        assert_eq!(task.owner_uid, "remote-owner");
        assert_eq!(task.editor_uid, uid);
        assert_eq!(task.status, "done");
        assert_eq!(task.arrived_at, 115);
    }

    #[test]
    fn changing_destination_or_reopening_clears_arrival() {
        let profile = Arc::new(RwLock::new(LocalProfile::default()));
        let map: MapStateHandle = Default::default();
        let (dispatcher, _events) = DispatcherHandle::recording();
        let groups = BTreeSet::new();
        let created = apply(
            &profile,
            &map,
            &dispatcher,
            Change::Create(task()),
            &groups,
            None,
        )
        .unwrap();
        let mut arrived = created.task;
        arrived.arrived_at = 115;
        arrived.status = "done".into();
        let arrived = apply(
            &profile,
            &map,
            &dispatcher,
            Change::Update(arrived),
            &groups,
            None,
        )
        .unwrap();
        let mut reopened = arrived.task;
        reopened.status = "open".into();
        let reopened = apply(
            &profile,
            &map,
            &dispatcher,
            Change::Update(reopened),
            &groups,
            None,
        )
        .unwrap();
        assert_eq!(reopened.task.arrived_at, 0);

        let mut retargeted = reopened.task;
        retargeted.arrived_at = 150;
        retargeted.location = Some(Location::Position(Point {
            lat: 59.5,
            lon: 24.7,
        }));
        let retargeted = apply(
            &profile,
            &map,
            &dispatcher,
            Change::Update(retargeted),
            &groups,
            None,
        )
        .unwrap();
        assert_eq!(retargeted.task.arrived_at, 0);
    }
}
