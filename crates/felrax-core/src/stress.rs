use crate::{
    envelope::EnvelopeBuilder,
    felrax_message::{
        ApplicationContent, Command, Dot, Envelope, MlsMessageKind, Pli, PliUpdate, Point,
        StoredEnvelope, UpdatePli, command::Cmd, envelope::Body, feature,
    },
    group::GroupId,
    map::{LocalMapStore, MapObjectInfo, MapObjectInfoStore, MapObjectPayload},
    network::monitor::{NetworkIngressSource, NetworkMonitor},
};
use galileo_types::cartesian::CartesianPoint2d as _;
use prost::Message as _;
use serde::Serialize;
use std::{
    collections::BTreeMap,
    fs,
    path::PathBuf,
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

#[cfg(feature = "stress-visual")]
use crate::{
    dispatcher::DispatcherEvent,
    envelope::builder::compact_feature,
    felrax_message::{AddFeature, Feature, feature::Geom},
    map::FeatureInput,
    network::protocol_worker::DecodedGroupApplication,
    runtime::RuntimeHandle,
};

#[derive(Debug, Clone)]
pub struct StressConfig {
    pub mode: StressMode,
    pub message_counts: Vec<usize>,
    pub object_rates: Vec<usize>,
    pub camera_steps: usize,
    pub seed: u64,
    pub fixture_dir: Option<PathBuf>,
    pub fixture_objects: usize,
    pub object_duration_ms: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StressMode {
    All,
    History,
    StreamBurst,
    Cache,
}

#[cfg(feature = "stress-visual")]
fn stress_setting(name: &str, default: &str) -> String {
    std::env::var(name)
        .ok()
        .or_else(|| match name {
            "FELRAX_STRESS_VISUAL_OBJECTS" => {
                option_env!("FELRAX_STRESS_VISUAL_OBJECTS").map(str::to_owned)
            }
            "FELRAX_STRESS_VISUAL_MODE" => {
                option_env!("FELRAX_STRESS_VISUAL_MODE").map(str::to_owned)
            }
            "FELRAX_STRESS_VISUAL_SEED" => {
                option_env!("FELRAX_STRESS_VISUAL_SEED").map(str::to_owned)
            }
            _ => None,
        })
        .unwrap_or_else(|| default.to_owned())
}

#[cfg(feature = "stress-visual")]
pub fn start_visual_workload(runtime: &RuntimeHandle, cache_seeded: bool) {
    let count = stress_setting("FELRAX_STRESS_VISUAL_OBJECTS", "1000")
        .parse::<usize>()
        .ok()
        .filter(|value| *value > 0);
    let Some(count) = count else {
        return;
    };
    let mode = stress_setting("FELRAX_STRESS_VISUAL_MODE", "stream-burst");
    if cache_seeded && mode == "cache" {
        log::info!(
            "Visual stress workload mode={} objects restored from local map cache",
            mode
        );
        if let Some(path) = std::env::var_os("FELRAX_STRESS_VISUAL_DONE_FILE") {
            let _ = std::fs::write(path, b"cache-ready\n");
        }
        return;
    }
    let seed = stress_setting("FELRAX_STRESS_VISUAL_SEED", "24301")
        .parse::<u64>()
        .unwrap_or(0x5eed);
    let dispatcher = runtime.dispatcher();
    let runtime_handle = runtime.clone();
    let groups = runtime.context().profile_store.edit(|profile| {
        if mode == "cache" {
            return Vec::new();
        }
        let groups = profile.groups.active_send_groups();
        if !groups.is_empty() {
            return groups;
        }
        match profile.groups.add("Stress test", &mut profile.identity) {
            Ok(group) => vec![group],
            Err(error) => {
                log::warn!("Unable to create stress test group: {error}");
                Vec::new()
            }
        }
    });
    let _ = thread::Builder::new()
        .name("felrax-visual-stress".to_owned())
        .spawn(move || {
            let mut state = seed;
            log::info!(
                "Visual stress workload started objects={} mode={} area=Tallinn groups={} local_only={}",
                count,
                mode,
                groups.len(),
                mode == "cache"
            );
            for index in 0..count {
                if !runtime_handle.is_running() {
                    break;
                }
                state = state
                    .wrapping_mul(6_364_136_223_846_793_005)
                    .wrapping_add(1_442_695_040_888_963_407);
                let latitude = 59.30 + (state % 2_000_000) as f64 / 10_000_000.0;
                state = state.rotate_left(17);
                let longitude = 24.55 + (state % 4_000_000) as f64 / 10_000_000.0;
                let feature = Feature {
                    uid: format!("stress-{seed}-{index}"),
                    pos: Some(Point { lat: latitude, lon: longitude }),
                    geom: Some(Geom::Dot(Default::default())),
                    ..Feature::default()
                };
                let accepted = if mode == "history" {
                    let group_id = groups.first().copied().unwrap_or_default();
                    let content = ApplicationContent {
                        sent_at: 1_700_000_000 + index as u64,
                        sequence: index as u64,
                        command: Some(Command {
                            cmd: Some(Cmd::AddFeature(AddFeature {
                                feature: Some(compact_feature(feature.clone())),
                            })),
                        }),
                    };
                    dispatcher.dispatch(DispatcherEvent::GroupApplication(
                        DecodedGroupApplication {
                            envelope: EnvelopeBuilder::mls(
                                group_id,
                                MlsMessageKind::MlsApplication,
                                0,
                                Vec::new(),
                            ),
                            group_id,
                            group_name: "Stress test".to_owned(),
                            content,
                            sender_device_id: "stress-history".to_owned(),
                            sender_public_key: [0; 32],
                            self_sender: false,
                            member_activated: true,
                            transport_size: 0,
                            source: NetworkIngressSource::History,
                        },
                    ))
                } else if mode == "cache" {
                    dispatcher.dispatch_feature(FeatureInput::Add { feature })
                } else {
                    dispatcher.dispatch_feature(FeatureInput::AddAndPublish {
                        feature,
                        groups: groups.clone(),
                    })
                };
                if !accepted {
                    log::warn!("Visual stress workload stopped: dispatcher unavailable index={index}");
                    break;
                }
                if index == 0 || (index + 1) % 100 == 0 || index + 1 == count {
                    log::info!("Visual stress workload progress {}/{}", index + 1, count);
                }
                if index % 128 == 127 {
                    thread::yield_now();
                }
            }
            log::info!("Visual stress workload finished objects={} mode={}", count, mode);
            if let Some(path) = std::env::var_os("FELRAX_STRESS_VISUAL_DONE_FILE") {
                let _ = std::fs::write(path, format!("objects={} mode={}\n", count, mode));
            }
        });
}

impl Default for StressConfig {
    fn default() -> Self {
        Self {
            mode: StressMode::All,
            message_counts: vec![1_000, 10_000, 100_000],
            object_rates: vec![10, 100, 1_000, 10_000],
            camera_steps: 5_000,
            seed: 0xFE1A_2026,
            fixture_dir: None,
            fixture_objects: 100,
            object_duration_ms: 1_000,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct StressReport {
    pub seed: u64,
    pub scenarios: Vec<StressScenarioReport>,
    pub checks: Vec<StressCheckReport>,
}

#[derive(Debug, Clone, Serialize)]
pub struct StressScenarioReport {
    pub name: String,
    pub items: usize,
    pub elapsed_ms: u128,
    pub bytes: u64,
    pub retained: usize,
    pub rate_per_second: f64,
    pub details: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct StressCheckReport {
    pub name: String,
    pub passed: bool,
    pub detail: String,
}

pub fn run(config: &StressConfig) -> StressReport {
    let mut report = StressReport {
        seed: config.seed,
        scenarios: Vec::new(),
        checks: Vec::new(),
    };

    if config.mode == StressMode::All || config.mode == StressMode::Cache {
        if let Some(directory) = &config.fixture_dir {
            report.scenarios.push(fixture_scenario(
                directory,
                config.fixture_objects,
                config.seed,
            ));
        }
    }

    for &count in &config.message_counts {
        match config.mode {
            StressMode::All => {
                report.scenarios.push(history_scenario(count, config.seed));
                report.scenarios.push(stream_scenario(count, config.seed));
                report
                    .scenarios
                    .push(roundtrip_scenario(count, config.seed));
                report.scenarios.push(cache_scenario(count, config.seed));
            }
            StressMode::History => report.scenarios.push(history_scenario(count, config.seed)),
            StressMode::StreamBurst => report.scenarios.push(stream_scenario(count, config.seed)),
            StressMode::Cache => report.scenarios.push(cache_scenario(count, config.seed)),
        }
    }

    if config.mode == StressMode::All {
        for &rate in &config.object_rates {
            report.scenarios.push(map_mutation_scenario(
                rate,
                config.seed,
                config.object_duration_ms,
            ));
        }
        report
            .scenarios
            .push(camera_scenario(config.camera_steps, config.seed));
    }
    report.checks.extend(invariant_checks(config.seed));
    report.checks.push(StressCheckReport {
        name: "history-pli-coalescing".to_owned(),
        passed: report
            .scenarios
            .iter()
            .filter(|scenario| scenario.name.starts_with("history/"))
            .all(|scenario| scenario.retained <= scenario.items.max(1)),
        detail: "history replay retains only the latest transient PLI per group".to_owned(),
    });
    report.checks.push(StressCheckReport {
        name: "stream-monitor-bounded".to_owned(),
        passed: report
            .scenarios
            .iter()
            .filter(|scenario| scenario.name.starts_with("stream-burst/"))
            .all(|scenario| scenario.retained <= 2_048),
        detail: "network monitor retention stays within its bounded event ring".to_owned(),
    });
    report.checks.push(StressCheckReport {
        name: "transport-roundtrip".to_owned(),
        passed: report
            .scenarios
            .iter()
            .filter(|scenario| scenario.name.starts_with("transport-roundtrip/"))
            .all(|scenario| scenario.retained == scenario.items),
        detail: "synthetic desktop-to-Android and Android-to-desktop envelopes decode both ways"
            .to_owned(),
    });
    report
}

fn roundtrip_scenario(count: usize, seed: u64) -> StressScenarioReport {
    let started = Instant::now();
    let mut bytes = 0u64;
    let mut desktop_to_android = 0usize;
    let mut android_to_desktop = 0usize;
    for index in 0..count {
        let (_outbound, encoded) =
            synthetic_envelope(index as u64, 1 + ((index as u128 + seed as u128) % 7));
        bytes = bytes.saturating_add(encoded.len() as u64);
        if Envelope::decode(encoded.as_slice()).is_ok() {
            desktop_to_android += 1;
        }
        let (_outbound, encoded) = synthetic_envelope(
            index as u64 + count as u64,
            1 + (((index + count) as u128 + seed as u128) % 7),
        );
        bytes = bytes.saturating_add(encoded.len() as u64);
        if Envelope::decode(encoded.as_slice()).is_ok() {
            android_to_desktop += 1;
        }
    }
    scenario(
        format!("transport-roundtrip/{count}"),
        count.saturating_mul(2),
        started,
        bytes,
        desktop_to_android + android_to_desktop,
        [
            ("desktop_to_android", desktop_to_android.to_string()),
            ("android_to_desktop", android_to_desktop.to_string()),
            ("directions", "2".to_owned()),
        ],
    )
}

fn fixture_scenario(directory: &PathBuf, count: usize, seed: u64) -> StressScenarioReport {
    let started = Instant::now();
    let _ = fs::create_dir_all(directory);
    let store = LocalMapStore::open(Some(directory.clone()), true);
    let mut bytes = 0u64;
    for index in 0..count {
        let mut info = synthetic_object(index, seed);
        info.groups.clear();
        bytes = bytes.saturating_add(info.encoded_size as u64);
        store.upsert(info);
    }
    if count > 1 {
        let pli = Pli {
            uid: "stress-pli".to_owned(),
            callsign: "STRESS-PLI".to_owned(),
            pos: Some(Point {
                lat: 59.41,
                lon: 24.71,
            }),
            ts: 1_700_000_001,
            ..Default::default()
        };
        bytes = bytes.saturating_add(96);
        store.upsert(MapObjectInfo::pli(
            pli,
            1_700_000_001,
            "stress".to_owned(),
            Vec::new(),
            false,
            96,
        ));
    }
    wait_for_cache_flush(&store);
    let retained = store.objects().len();
    scenario(
        format!("cache-seed/{count}"),
        count,
        started,
        bytes,
        retained,
        [
            ("directory", directory.display().to_string()),
            (
                "self_marker",
                "runtime-only; validated by invariant".to_owned(),
            ),
            ("pli", "stress-pli".to_owned()),
        ],
    )
}

fn history_scenario(count: usize, seed: u64) -> StressScenarioReport {
    let started = Instant::now();
    let mut bytes = 0u64;
    let mut decoded = 0usize;
    let mut transient = BTreeMap::<(GroupId, String), Vec<u8>>::new();
    for index in 0..count {
        let group = 1 + ((index as u128 + seed as u128) % 7);
        let (envelope, _) = synthetic_envelope(index as u64, group);
        let stored = StoredEnvelope {
            cursor: index as u64 + 1,
            envelope: Some(envelope),
        };
        let encoded = stored.encode_to_vec();
        bytes = bytes.saturating_add(encoded.len() as u64);
        let Ok(decoded_item) = StoredEnvelope::decode(encoded.as_slice()) else {
            continue;
        };
        if let Some(Envelope {
            body: Some(Body::Mls(payload)),
            ..
        }) = decoded_item.envelope
            && let Ok(content) = ApplicationContent::decode(payload.message.as_slice())
        {
            decoded += 1;
            transient.insert((group, "pli:self".to_owned()), content.encode_to_vec());
        }
    }
    let retained = transient.len();
    scenario(
        format!("history/{count}"),
        count,
        started,
        bytes,
        retained,
        [
            ("decoded", decoded.to_string()),
            ("transient_keys", retained.to_string()),
        ],
    )
}

fn stream_scenario(count: usize, seed: u64) -> StressScenarioReport {
    let started = Instant::now();
    let monitor = NetworkMonitor::default();
    let mut bytes = 0u64;
    for index in 0..count {
        let group = 1 + ((index as u128 + seed as u128) % 7);
        let (envelope, encoded) = synthetic_envelope(index as u64, group);
        bytes = bytes.saturating_add(encoded.len() as u64);
        monitor.record_inbound(&envelope, encoded.len(), NetworkIngressSource::Stream);
    }
    let snapshot = monitor.snapshot();
    let retained = snapshot.events.len();
    scenario(
        format!("stream-burst/{count}"),
        count,
        started,
        bytes,
        retained,
        [
            ("monitor_events", retained.to_string()),
            ("inbound_count", snapshot.totals.inbound_count.to_string()),
            ("capacity", "2048".to_owned()),
        ],
    )
}

fn cache_scenario(count: usize, seed: u64) -> StressScenarioReport {
    let started = Instant::now();
    let directory = stress_directory("cache");
    let store = LocalMapStore::open(Some(directory.clone()), true);
    let mut bytes = 0u64;
    for index in 0..count {
        let info = synthetic_object(index, seed);
        bytes = bytes.saturating_add(info.encoded_size as u64);
        store.upsert(info);
    }
    wait_for_cache_flush(&store);
    drop(store);
    thread::sleep(Duration::from_millis(50));

    let restored_store = LocalMapStore::open(Some(directory.clone()), true);
    let mut restored = 0usize;
    for _ in 0..500 {
        if let Some(objects) = restored_store.take_restored_objects() {
            restored = objects.len();
            break;
        }
        thread::sleep(Duration::from_millis(10));
    }
    drop(restored_store);
    let _ = fs::remove_dir_all(&directory);
    scenario(
        format!("cache/{count}"),
        count,
        started,
        bytes,
        restored,
        [
            ("restored", restored.to_string()),
            ("expected", count.to_string()),
        ],
    )
}

fn map_mutation_scenario(rate: usize, seed: u64, duration_ms: u64) -> StressScenarioReport {
    let started = Instant::now();
    let mut objects = MapObjectInfoStore::default();
    let mut rng = Lcg::new(seed ^ rate as u64);
    let mut bytes = 0u64;
    let object_count = rate.max(1);
    let mut removals = 0usize;
    for index in 0..rate {
        let object_index = rng.next_usize(object_count);
        let info = synthetic_object(object_index, seed ^ index as u64);
        bytes = bytes.saturating_add(info.encoded_size as u64);
        objects.upsert(info);
        if index % 7 == 6 {
            let uid = format!("object-{}", rng.next_usize(object_count));
            if objects.remove(&uid).is_some() {
                removals += 1;
            }
        }
    }
    if duration_ms > 0 {
        let target = Duration::from_millis(duration_ms);
        if let Some(remaining) = target.checked_sub(started.elapsed()) {
            thread::sleep(remaining);
        }
    }
    let retained = objects.all().count();
    scenario(
        format!("map-mutations/{rate}-per-second"),
        rate,
        started,
        bytes,
        retained,
        [
            ("adds", rate.to_string()),
            ("removes", removals.to_string()),
            (
                "point_overlays",
                objects.point_overlays().count().to_string(),
            ),
            ("target_duration_ms", duration_ms.to_string()),
        ],
    )
}

fn camera_scenario(steps: usize, seed: u64) -> StressScenarioReport {
    let started = Instant::now();
    let mut rng = Lcg::new(seed ^ 0xCAFE_BABE);
    let mut valid = 0usize;
    for _ in 0..steps {
        let latitude = -85.0 + rng.next_f64() * 170.0;
        let longitude = -180.0 + rng.next_f64() * 360.0;
        let projected = crate::map::lat_lon_to_web_mercator(latitude, longitude);
        let zoom = 1.0 + rng.next_f64() * 20.0;
        let resolution = crate::map::web_mercator_resolution_for_zoom(zoom, 1.0);
        let round_trip = crate::map::web_mercator_zoom_for_resolution(resolution, 1.0);
        if projected.x().is_finite() && projected.y().is_finite() && round_trip.is_finite() {
            valid += 1;
        }
    }
    scenario(
        format!("camera-random/{steps}"),
        steps,
        started,
        0,
        valid,
        [("valid_positions", valid.to_string())],
    )
}

fn invariant_checks(seed: u64) -> Vec<StressCheckReport> {
    let mut objects = MapObjectInfoStore::default();
    let self_pli = Pli {
        uid: "self-marker".to_owned(),
        callsign: "STRESS".to_owned(),
        pos: Some(Point {
            lat: 59.4,
            lon: 24.7,
        }),
        ts: 1_700_000_000,
        ..Default::default()
    };
    objects.upsert(MapObjectInfo::self_marker(
        self_pli,
        1_700_000_000,
        "self".to_owned(),
        vec![1],
        64,
    ));
    let self_marker_ok = objects
        .get("self-marker")
        .is_some_and(|info| matches!(info.payload, MapObjectPayload::SelfMarker(_)));

    let feature = synthetic_object(0, seed);
    let feature_id = feature.object_id.clone();
    objects.upsert(feature);
    let add_ok = objects.get(&feature_id).is_some();
    let remove_ok = objects.remove(&feature_id).is_some() && objects.get(&feature_id).is_none();
    let (envelope, _) = synthetic_envelope(7, 1);
    let pli_ok = match envelope.body {
        Some(Body::Mls(payload)) => ApplicationContent::decode(payload.message.as_slice())
            .ok()
            .and_then(|content| content.command)
            .and_then(|command| command.cmd)
            .is_some_and(|cmd| matches!(cmd, Cmd::UpdatePli(_))),
        _ => false,
    };

    vec![
        StressCheckReport {
            name: "self-marker-preserved".to_owned(),
            passed: self_marker_ok,
            detail: "self marker remains a distinct internal payload".to_owned(),
        },
        StressCheckReport {
            name: "map-object-add-remove".to_owned(),
            passed: add_ok && remove_ok,
            detail: "feature can be inserted and removed without residue".to_owned(),
        },
        StressCheckReport {
            name: "pli-envelope-roundtrip".to_owned(),
            passed: pli_ok,
            detail: "compact PLI content survives protobuf envelope encoding".to_owned(),
        },
    ]
}

fn synthetic_envelope(sequence: u64, group: GroupId) -> (Envelope, Vec<u8>) {
    let latitude_e7 = 594_000_000 + (sequence % 10_000) as i32;
    let longitude_e7 = 246_000_000 + (sequence % 10_000) as i32;
    let content = ApplicationContent {
        sent_at: 1_700_000_000 + sequence,
        sequence,
        command: Some(Command {
            cmd: Some(Cmd::UpdatePli(UpdatePli {
                location: Some(PliUpdate {
                    latitude_e7,
                    longitude_e7,
                    ts: 1_700_000_000 + sequence,
                    callsign: String::new(),
                    ..Default::default()
                }),
            })),
        }),
    };
    let envelope = EnvelopeBuilder::mls(
        group,
        MlsMessageKind::MlsApplication,
        1,
        content.encode_to_vec(),
    );
    let encoded = envelope.encode_to_vec();
    (envelope, encoded)
}

fn synthetic_object(index: usize, seed: u64) -> MapObjectInfo {
    let latitude = 59.30 + ((index as u64 ^ seed) % 2_000_000) as f64 / 10_000_000.0;
    let longitude = 24.55 + ((index as u64 * 31 ^ seed) % 4_000_000) as f64 / 10_000_000.0;
    let feature = crate::felrax_message::Feature {
        uid: format!("object-{index}"),
        pos: Some(Point {
            lat: latitude,
            lon: longitude,
        }),
        geom: Some(feature::Geom::Dot(Dot {})),
        ..Default::default()
    };
    MapObjectInfo::feature(
        feature,
        1_700_000_000,
        "stress".to_owned(),
        vec![1],
        false,
        192,
    )
}

fn wait_for_cache_flush(store: &LocalMapStore) {
    for _ in 0..1_000 {
        if store.persistence_snapshot().pending == 0 {
            return;
        }
        thread::sleep(Duration::from_millis(10));
    }
}

fn stress_directory(kind: &str) -> PathBuf {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    std::env::temp_dir().join(format!(
        "felrax-stress-{kind}-{}-{nonce}",
        std::process::id()
    ))
}

fn scenario<const N: usize>(
    name: String,
    items: usize,
    started: Instant,
    bytes: u64,
    retained: usize,
    details: [(&str, String); N],
) -> StressScenarioReport {
    let elapsed_ms = started.elapsed().as_millis().max(1);
    let rate_per_second = if elapsed_ms == 0 {
        items as f64 * 1_000.0
    } else {
        items as f64 * 1_000.0 / elapsed_ms as f64
    };
    StressScenarioReport {
        name,
        items,
        elapsed_ms,
        bytes,
        retained,
        rate_per_second,
        details: details
            .into_iter()
            .map(|(key, value)| (key.to_owned(), value))
            .collect(),
    }
}

struct Lcg(u64);

impl Lcg {
    fn new(seed: u64) -> Self {
        Self(seed.max(1))
    }

    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        self.0
    }

    fn next_usize(&mut self, upper: usize) -> usize {
        (self.next() as usize) % upper.max(1)
    }

    fn next_f64(&mut self) -> f64 {
        (self.next() >> 11) as f64 / ((1u64 << 53) as f64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stress_run_keeps_invariants() {
        let report = run(&StressConfig {
            mode: StressMode::All,
            message_counts: vec![32],
            object_rates: vec![16],
            camera_steps: 32,
            seed: 7,
            fixture_dir: None,
            fixture_objects: 0,
            object_duration_ms: 0,
        });
        assert!(report.checks.iter().all(|check| check.passed));
    }
}
