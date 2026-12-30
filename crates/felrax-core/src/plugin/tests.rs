use super::{
    Duration, Instant, PLUGIN_API_VERSION, PluginCommand, PluginEvent, PluginEventEnvelope,
    PluginGroup, PluginHost, PluginRequestEnvelope, PluginResult, PluginSessionHealth,
    PublishUpdate, SESSION_UNRESPONSIVE_AFTER, capability, namespaced_id,
};
use crate::{
    dispatcher::Dispatcher,
    felrax_message::{Ack, Dot, Envelope, Feature, Point, Version, envelope, feature},
    group::{Group, display_group_id},
    map::{MapController, MapObjectInfo, MapStateHandle},
    network::{
        bus::{NetworkBus, PublishDisposition, PublishUpdateKind},
        protocol_worker::GroupMessageWorker,
    },
    profile::{Identity, load_profile_store},
};
use std::{path::PathBuf, sync::Arc};

#[test]
fn plugin_owned_ids_are_namespaced() {
    assert_eq!(namespaced_id("demo", "target").unwrap(), "demo:target");
    assert_eq!(namespaced_id("demo", "demo:target").unwrap(), "demo:target");
    assert!(namespaced_id("demo", "other:target").is_err());
}

#[test]
fn connect_is_the_only_handshake_wire_name() {
    let request = PluginRequestEnvelope {
        request_id: "connect".to_owned(),
        session_id: None,
        command: PluginCommand::Connect {
            plugin_id: "test.plugin".to_owned(),
            api_version: PLUGIN_API_VERSION,
            token: None,
            capabilities: Vec::new(),
        },
    };
    let json = serde_json::to_value(request).unwrap();
    assert_eq!(json["type"], "connect");
    assert_eq!(json["requestId"], "connect");
    assert_eq!(json["pluginId"], "test.plugin");
    assert_eq!(json["apiVersion"], PLUGIN_API_VERSION);
    assert!(serde_json::from_value::<PluginRequestEnvelope>(json).is_ok());
    assert!(
        serde_json::from_value::<PluginRequestEnvelope>(serde_json::json!({
            "requestId": "old-handshake",
            "type": "hello",
            "pluginId": "test.plugin",
            "apiVersion": PLUGIN_API_VERSION
        }))
        .is_err()
    );
}

#[test]
fn invite_decision_has_distinct_envelope_and_invite_request_ids() {
    let request = PluginRequestEnvelope {
        request_id: "web-1".to_owned(),
        session_id: Some(7),
        command: PluginCommand::DecideNearbyInvite {
            invite_request_id: "invite-1".to_owned(),
            accepted: true,
        },
    };
    let json = serde_json::to_value(&request).unwrap();
    assert_eq!(json["requestId"], "web-1");
    assert_eq!(json["inviteRequestId"], "invite-1");

    let decoded: PluginRequestEnvelope = serde_json::from_value(json).unwrap();
    assert_eq!(decoded.request_id, "web-1");
    assert!(matches!(
        decoded.command,
        PluginCommand::DecideNearbyInvite {
            invite_request_id,
            accepted: true,
        } if invite_request_id == "invite-1"
    ));
}

#[test]
fn network_ack_and_event_use_camel_case_fields() {
    let ack = serde_json::to_value(PluginResult::NetworkAck {
        data_base64: "AQID".to_owned(),
    })
    .unwrap();
    assert_eq!(ack["dataBase64"], "AQID");

    let event = serde_json::to_value(PluginEvent::NetworkEnvelope {
        data_base64: "BAUG".to_owned(),
    })
    .unwrap();
    assert_eq!(event["dataBase64"], "BAUG");
}

#[test]
fn group_snapshot_does_not_serialize_secrets() {
    let identity = Identity::generate();
    let json = serde_json::to_string(&PluginGroup::from(&Group::new("Alpha", &identity))).unwrap();
    assert!(!json.contains("secret"));
    assert!(!json.contains("passphrase"));
    assert!(!json.contains("pin"));
}

fn test_host(
    capabilities: &[&str],
) -> (
    Arc<PluginHost>,
    MapStateHandle,
    u64,
    PathBuf,
    Dispatcher,
    GroupMessageWorker,
) {
    let directory =
        std::env::temp_dir().join(format!("felrax-plugin-test-{}", uuid::Uuid::new_v4()));
    let profile_store = load_profile_store(&directory);
    let network = Arc::new(NetworkBus::new());
    let protocol_worker =
        GroupMessageWorker::start(profile_store.clone(), network.clone()).unwrap();
    let dispatcher = Dispatcher::new(MapController::new(
        profile_store.clone(),
        protocol_worker.handle(),
    ));
    let map_state = dispatcher.map_state();
    let host = PluginHost::new(
        profile_store,
        map_state.clone(),
        dispatcher.handle(),
        network,
    );
    host.register_plugin(
        "test.plugin",
        capabilities.iter().map(|value| (*value).to_owned()),
        Some("token".to_owned()),
    );
    let response = host.handle(PluginRequestEnvelope {
        request_id: "connect".to_owned(),
        session_id: None,
        command: PluginCommand::Connect {
            plugin_id: "test.plugin".to_owned(),
            api_version: PLUGIN_API_VERSION,
            token: Some("token".to_owned()),
            capabilities: capabilities
                .iter()
                .map(|value| (*value).to_owned())
                .collect(),
        },
    });
    assert!(response.ok, "{:?}", response.error);
    (
        host,
        map_state,
        response.session_id.unwrap(),
        directory,
        dispatcher,
        protocol_worker,
    )
}

#[test]
fn group_changes_produce_ordered_secret_free_events() {
    let (host, _, session_id, directory, _dispatcher, _protocol_worker) = test_host(&[
        capability::GROUPS_READ,
        capability::GROUPS_CREATE,
        capability::GROUPS_CREDENTIALS_WRITE,
    ]);
    let subscribed = host.handle(PluginRequestEnvelope {
        request_id: "subscribe".to_owned(),
        session_id: Some(session_id),
        command: PluginCommand::Subscribe {
            groups: true,
            map_objects: false,
            network: false,
            presence: false,
            discovery: false,
            include_snapshot: true,
        },
    });
    assert!(subscribed.ok);
    let created = host.handle(PluginRequestEnvelope {
        request_id: "create".to_owned(),
        session_id: Some(session_id),
        command: PluginCommand::CreateGroup {
            name: "Alpha".to_owned(),
        },
    });
    assert!(created.ok);
    let event: PluginEventEnvelope =
        serde_json::from_slice(&host.poll_json(session_id).unwrap()).unwrap();
    assert!(matches!(event.event, PluginEvent::GroupAdded { .. }));
    let json = serde_json::to_string(&event).unwrap();
    assert!(!json.contains("correct horse battery staple"));
    let _ = std::fs::remove_dir_all(directory);
}

#[test]
fn map_object_snapshot_and_events_include_plugin_owner_and_revision() {
    let (host, map_state, session_id, directory, _dispatcher, _protocol_worker) =
        test_host(&[capability::MAP_OBJECTS_READ]);
    assert!(
        host.handle(PluginRequestEnvelope {
            request_id: "subscribe".to_owned(),
            session_id: Some(session_id),
            command: PluginCommand::Subscribe {
                groups: false,
                map_objects: true,
                network: false,
                presence: false,
                discovery: false,
                include_snapshot: true,
            },
        })
        .ok
    );
    let mut info = MapObjectInfo::feature(
        Feature {
            uid: "test.plugin:marker".to_owned(),
            pos: Some(Point {
                lat: 59.4,
                lon: 24.7,
            }),
            geom: Some(feature::Geom::Dot(Dot {})),
            ..Default::default()
        },
        10,
        "sender".to_owned(),
        Vec::new(),
        true,
        0,
    );
    info.owner_plugin_id = Some("test.plugin".to_owned());
    info.plugin_persistent = true;
    map_state.read().object_info.write().upsert(info);
    host.refresh();
    let event: PluginEventEnvelope =
        serde_json::from_slice(&host.poll_json(session_id).unwrap()).unwrap();
    let PluginEvent::MapObjectAdded { object, .. } = event.event else {
        panic!("expected map object added event");
    };
    assert_eq!(object.owner_plugin_id.as_deref(), Some("test.plugin"));
    assert_eq!(object.revision, 1);
    let _ = std::fs::remove_dir_all(directory);
}

#[test]
fn session_ids_survive_json_number_parsing_in_java_and_javascript() {
    for _ in 0..64 {
        let (_, _, session_id, directory, _dispatcher, _protocol_worker) =
            test_host(&[capability::GROUPS_READ]);
        assert!(
            session_id < (1 << 53),
            "session id {session_id} exceeds 2^53 - 1"
        );
        let _ = std::fs::remove_dir_all(directory);
    }
}

#[test]
fn ungranted_capability_is_rejected() {
    let (host, _, session_id, directory, _dispatcher, _protocol_worker) =
        test_host(&[capability::GROUPS_READ]);
    let response = host.handle(PluginRequestEnvelope {
        request_id: "denied".to_owned(),
        session_id: Some(session_id),
        command: PluginCommand::CreateGroup {
            name: "Denied".to_owned(),
        },
    });
    assert_eq!(response.error.unwrap().code, "capabilityDenied");
    let _ = std::fs::remove_dir_all(directory);
}

#[test]
fn heartbeat_and_poll_refresh_session_health() {
    let (host, _, session_id, directory, _dispatcher, _protocol_worker) = test_host(&[]);
    {
        let mut state = host.state.lock();
        let session = state.sessions.get_mut(&session_id).unwrap();
        session.last_seen = 0;
        session.last_seen_at = Instant::now() - SESSION_UNRESPONSIVE_AFTER - Duration::from_secs(1);
    }
    assert_eq!(host.statuses()[0].health, PluginSessionHealth::Unresponsive);

    assert!(host.poll_json(session_id).is_none());
    assert_eq!(host.statuses()[0].health, PluginSessionHealth::Healthy);

    let response = host.handle(PluginRequestEnvelope {
        request_id: "heartbeat".to_owned(),
        session_id: Some(session_id),
        command: PluginCommand::Heartbeat,
    });
    assert!(matches!(
        response.result,
        Some(PluginResult::Heartbeat { server_time }) if server_time > 0
    ));
    let _ = std::fs::remove_dir_all(directory);
}

#[test]
fn network_envelopes_bypass_ordinary_plugin_events() {
    let (host, _, session_id, directory, _dispatcher, _protocol_worker) = test_host(&[
        capability::NETWORK_TRANSPORT,
        capability::GROUPS_READ,
        capability::GROUPS_CREATE,
        capability::GROUPS_CREDENTIALS_WRITE,
    ]);
    assert!(
        host.handle(PluginRequestEnvelope {
            request_id: "subscribe".to_owned(),
            session_id: Some(session_id),
            command: PluginCommand::Subscribe {
                groups: true,
                map_objects: false,
                network: true,
                presence: false,
                discovery: false,
                include_snapshot: false,
            },
        })
        .ok
    );
    assert!(
        host.handle(PluginRequestEnvelope {
            request_id: "create".to_owned(),
            session_id: Some(session_id),
            command: PluginCommand::CreateGroup {
                name: "Alpha".to_owned(),
            },
        })
        .ok
    );
    host.network.send_envelope(Envelope {
        version: Version::Version1 as i32,
        transport_uid: vec![7; 16],
        group_id: vec![0; 16],
        body: Some(envelope::Body::Ack(Ack {
            uid: vec![1],
            ok: true,
        })),
    });

    let first: PluginEventEnvelope =
        serde_json::from_slice(&host.poll_json(session_id).unwrap()).unwrap();
    assert!(matches!(first.event, PluginEvent::NetworkEnvelope { .. }));
    let second: PluginEventEnvelope =
        serde_json::from_slice(&host.poll_json(session_id).unwrap()).unwrap();
    assert!(matches!(second.event, PluginEvent::GroupAdded { .. }));
    let _ = std::fs::remove_dir_all(directory);
}

#[test]
fn waiting_plugin_event_wakes_for_network_data() {
    let (host, _, session_id, directory, _dispatcher, _protocol_worker) =
        test_host(&[capability::NETWORK_TRANSPORT]);
    assert!(
        host.handle(PluginRequestEnvelope {
            request_id: "subscribe".to_owned(),
            session_id: Some(session_id),
            command: PluginCommand::Subscribe {
                groups: false,
                map_objects: false,
                network: true,
                presence: false,
                discovery: false,
                include_snapshot: false,
            },
        })
        .ok
    );
    assert!(host.poll_json(session_id).is_none());

    let waiting_host = host.clone();
    let waiter = std::thread::spawn(move || {
        waiting_host.wait_json(session_id, std::time::Duration::from_secs(2))
    });
    std::thread::sleep(std::time::Duration::from_millis(20));
    host.network.send_envelope(Envelope {
        version: Version::Version1 as i32,
        transport_uid: vec![8; 16],
        group_id: vec![0; 16],
        body: Some(envelope::Body::Ack(Ack {
            uid: vec![2],
            ok: true,
        })),
    });

    let bytes = waiter.join().unwrap().expect("event wait timed out");
    let event: PluginEventEnvelope = serde_json::from_slice(&bytes).unwrap();
    assert!(matches!(event.event, PluginEvent::NetworkEnvelope { .. }));
    let _ = std::fs::remove_dir_all(directory);
}

#[test]
fn reconnect_keeps_policy_and_drains_transport_outbox() {
    let (host, _, session_id, directory, _dispatcher, _protocol_worker) =
        test_host(&[capability::NETWORK_TRANSPORT]);
    assert!(
        host.handle(PluginRequestEnvelope {
            request_id: "subscribe-old".to_owned(),
            session_id: Some(session_id),
            command: PluginCommand::Subscribe {
                groups: false,
                map_objects: false,
                network: true,
                presence: false,
                discovery: false,
                include_snapshot: false,
            },
        })
        .ok
    );

    host.disconnect_plugin_sessions("test.plugin");
    assert_eq!(host.network.transport_status().active_transports, 0);
    assert_eq!(
        host.network.send_envelope(Envelope {
            version: Version::Version1 as i32,
            transport_uid: vec![9; 16],
            group_id: vec![0; 16],
            body: Some(envelope::Body::Ack(Ack {
                uid: vec![3],
                ok: true,
            })),
        }),
        PublishDisposition::Queued
    );

    let connected = host.handle(PluginRequestEnvelope {
        request_id: "reconnect".to_owned(),
        session_id: None,
        command: PluginCommand::Connect {
            plugin_id: "test.plugin".to_owned(),
            api_version: PLUGIN_API_VERSION,
            token: Some("token".to_owned()),
            capabilities: vec![capability::NETWORK_TRANSPORT.to_owned()],
        },
    });
    assert!(connected.ok, "{:?}", connected.error);
    let new_session_id = connected.session_id.unwrap();
    assert!(
        host.handle(PluginRequestEnvelope {
            request_id: "subscribe-new".to_owned(),
            session_id: Some(new_session_id),
            command: PluginCommand::Subscribe {
                groups: false,
                map_objects: false,
                network: true,
                presence: false,
                discovery: false,
                include_snapshot: false,
            },
        })
        .ok
    );
    let event: PluginEventEnvelope =
        serde_json::from_slice(&host.poll_json(new_session_id).unwrap()).unwrap();
    assert!(matches!(event.event, PluginEvent::NetworkEnvelope { .. }));
    let _ = std::fs::remove_dir_all(directory);
}

#[test]
fn reconnect_replaces_stale_session_and_wakes_the_active_session() {
    let (host, _, old_session_id, directory, _dispatcher, _protocol_worker) =
        test_host(&[capability::NETWORK_TRANSPORT]);
    assert!(
        host.handle(PluginRequestEnvelope {
            request_id: "subscribe-old".to_owned(),
            session_id: Some(old_session_id),
            command: PluginCommand::Subscribe {
                groups: false,
                map_objects: false,
                network: true,
                presence: false,
                discovery: false,
                include_snapshot: false,
            },
        })
        .ok
    );

    let connected = host.handle(PluginRequestEnvelope {
        request_id: "replace".to_owned(),
        session_id: None,
        command: PluginCommand::Connect {
            plugin_id: "test.plugin".to_owned(),
            api_version: PLUGIN_API_VERSION,
            token: Some("token".to_owned()),
            capabilities: vec![capability::NETWORK_TRANSPORT.to_owned()],
        },
    });
    assert!(connected.ok, "{:?}", connected.error);
    let active_session_id = connected.session_id.unwrap();
    assert!(host.poll_json(old_session_id).is_none());
    assert_eq!(host.network.transport_status().active_transports, 0);
    assert!(
        host.handle(PluginRequestEnvelope {
            request_id: "subscribe-active".to_owned(),
            session_id: Some(active_session_id),
            command: PluginCommand::Subscribe {
                groups: false,
                map_objects: false,
                network: true,
                presence: false,
                discovery: false,
                include_snapshot: false,
            },
        })
        .ok
    );

    let waiting_host = host.clone();
    let waiter = std::thread::spawn(move || {
        waiting_host.wait_json(active_session_id, std::time::Duration::from_secs(2))
    });
    std::thread::sleep(std::time::Duration::from_millis(20));
    host.network.send_envelope(Envelope {
        version: Version::Version1 as i32,
        transport_uid: vec![10; 16],
        group_id: vec![0; 16],
        body: Some(envelope::Body::Ack(Ack {
            uid: vec![4],
            ok: true,
        })),
    });

    let bytes = waiter.join().unwrap().expect("active session did not wake");
    let event: PluginEventEnvelope = serde_json::from_slice(&bytes).unwrap();
    assert!(matches!(event.event, PluginEvent::NetworkEnvelope { .. }));
    let _ = std::fs::remove_dir_all(directory);
}

#[test]
fn publish_returns_operation_id_and_emits_correlated_lifecycle_events() {
    let (host, map_state, session_id, directory, _dispatcher, _protocol_worker) = test_host(&[
        capability::MAP_OBJECTS_READ,
        capability::MAP_OBJECTS_WRITE_OWN,
        capability::MAP_OBJECTS_PUBLISH,
    ]);
    let group_id = host
        .profile_store
        .edit(|profile| profile.groups.add("Alpha", &mut profile.identity).unwrap());
    let object_id = "test.plugin:target".to_owned();
    let mut info = MapObjectInfo::feature(
        Feature {
            uid: object_id.clone(),
            pos: Some(Point {
                lat: 59.4,
                lon: 24.7,
            }),
            geom: Some(feature::Geom::Dot(Dot {})),
            ..Default::default()
        },
        1,
        "sender".to_owned(),
        Vec::new(),
        true,
        0,
    );
    info.owner_plugin_id = Some("test.plugin".to_owned());
    map_state.read().object_info.write().upsert(info);
    host.refresh();
    assert!(
        host.handle(PluginRequestEnvelope {
            request_id: "subscribe".to_owned(),
            session_id: Some(session_id),
            command: PluginCommand::Subscribe {
                groups: false,
                map_objects: true,
                network: false,
                presence: false,
                discovery: false,
                include_snapshot: false,
            },
        })
        .ok
    );
    let response = host.handle(PluginRequestEnvelope {
        request_id: "publish-request".to_owned(),
        session_id: Some(session_id),
        command: PluginCommand::PublishMapObject {
            id: object_id.clone(),
            groups: vec![display_group_id(group_id)],
        },
    });
    assert!(response.ok, "{:?}", response.error);
    let Some(PluginResult::PublishAccepted { operation_id }) = response.result else {
        panic!("expected publish operation ID");
    };

    host.publication_tx
        .send(PublishUpdate {
            operation_id: operation_id.clone(),
            object_id: object_id.clone(),
            group_id,
            kind: PublishUpdateKind::Queued,
        })
        .unwrap();
    host.refresh_publications();
    let queued: PluginEventEnvelope =
        serde_json::from_slice(&host.poll_json(session_id).unwrap()).unwrap();
    let PluginEvent::MapObjectPublishQueued {
        operation_id: queued_id,
        context,
        ..
    } = queued.event
    else {
        panic!("expected queued publication event");
    };
    assert_eq!(queued_id, operation_id);
    assert_eq!(context.cause, "plugin");
    assert_eq!(context.plugin_id.as_deref(), Some("test.plugin"));
    assert_eq!(context.request_id.as_deref(), Some("publish-request"));

    host.publication_tx
        .send(PublishUpdate {
            operation_id: operation_id.clone(),
            object_id,
            group_id,
            kind: PublishUpdateKind::Dispatched { transports: 1 },
        })
        .unwrap();
    host.refresh_publications();
    let dispatched: PluginEventEnvelope =
        serde_json::from_slice(&host.poll_json(session_id).unwrap()).unwrap();
    assert!(matches!(
        dispatched.event,
        PluginEvent::MapObjectPublishDispatched {
            operation_id: dispatched_id,
            transports: 1,
            ..
        } if dispatched_id == operation_id
    ));
    assert!(
        !host
            .state
            .lock()
            .publication_operations
            .contains_key(&operation_id)
    );
    let _ = std::fs::remove_dir_all(directory);
}

#[test]
fn drone_snapshot_rejects_duplicate_ids_before_dispatch() {
    use super::{DroneFeed, PluginPoint};

    let (host, _, session_id, directory, _dispatcher, _worker) = test_host(&[
        capability::MAP_OBJECTS_READ,
        capability::MAP_OBJECTS_WRITE_OWN,
    ]);
    let feed = DroneFeed::new("alpha", "Alpha", PluginPoint { lat: 1.0, lon: 2.0 });
    let request = PluginRequestEnvelope {
        request_id: "sync".into(),
        session_id: Some(session_id),
        command: PluginCommand::SyncDroneFeeds {
            feeds: vec![feed.clone(), feed],
        },
    };
    let wire = serde_json::to_value(&request).unwrap();
    assert_eq!(wire["type"], "syncDroneFeeds");
    let response = host.handle(serde_json::from_value(wire).unwrap());
    assert!(!response.ok);
    assert_eq!(response.error.unwrap().code, "invalidDroneFeed");
    let result = host.handle(PluginRequestEnvelope {
        request_id: "list".into(),
        session_id: Some(session_id),
        command: PluginCommand::ListDroneFeeds,
    });
    assert!(matches!(result.result, Some(PluginResult::DroneFeeds { feeds }) if feeds.is_empty()));
    let _ = std::fs::remove_dir_all(directory);
}

#[test]
fn drone_updates_before_the_first_refresh_reuse_the_reserved_objects() {
    use super::{DroneFeed, PluginPoint};

    let (host, _, session_id, directory, _dispatcher, _worker) = test_host(&[
        capability::MAP_OBJECTS_READ,
        capability::MAP_OBJECTS_WRITE_OWN,
    ]);
    let sync = |lat, feeds: &[&str]| {
        host.handle(PluginRequestEnvelope {
            request_id: "sync".into(),
            session_id: Some(session_id),
            command: PluginCommand::SyncDroneFeeds {
                feeds: feeds
                    .iter()
                    .map(|id| {
                        let mut feed = DroneFeed::new(*id, *id, PluginPoint { lat, lon: 2.0 });
                        feed.trail.push(PluginPoint { lat: 0.0, lon: 2.0 });
                        feed
                    })
                    .collect(),
            },
        })
    };
    for (lat, feeds) in [(1.0, &["alpha"][..]), (2.0, &["alpha", "bravo"])] {
        let response = sync(lat, feeds);
        assert!(response.ok, "{:?}", response.error);
    }
    assert_eq!(host.state.lock().owners.len(), 4);
    let _ = std::fs::remove_dir_all(directory);
}

#[test]
fn plugin_objects_keep_the_route_of_a_waypoint() {
    use crate::felrax_message::{MarkerRoute, MilGraphic};
    use crate::plugin::PluginFeature;

    let feature = Feature {
        uid: "waypoint".into(),
        geom: Some(feature::Geom::Milgraphic(MilGraphic {
            sidc: "FELRAX:SURVEY".into(),
            control_points: vec![Point {
                lat: 59.4,
                lon: 24.7,
            }],
            route: Some(MarkerRoute {
                marker_uid: "drone".into(),
                speed_kmh: 40,
            }),
            drawing_resolution: 12.5,
            width: 800.0,
        })),
        ..Default::default()
    };
    let object = PluginFeature::from_feature(&feature).unwrap();
    let json = serde_json::to_string(&object).unwrap();
    let object: PluginFeature = serde_json::from_str(&json).unwrap();
    assert_eq!(object.to_feature().unwrap(), feature);
}

#[test]
fn a_plugin_update_keeps_the_outline_unless_it_names_one() {
    use crate::felrax_message::MilSymbol;
    use crate::map::MapObjectInfo;
    use crate::plugin::{PluginFeature, PluginGeometry};

    let (host, map_state, session_id, directory, _dispatcher, _worker) = test_host(&[
        capability::MAP_OBJECTS_READ,
        capability::MAP_OBJECTS_WRITE_ANY,
    ]);
    let feature = Feature {
        uid: "unit".into(),
        pos: Some(Point {
            lat: 59.4,
            lon: 24.7,
        }),
        geom: Some(feature::Geom::Milsymbol(MilSymbol {
            sidc: "130310000012110000000000000000".into(),
            outline: Some(true),
            ..Default::default()
        })),
        ..Default::default()
    };
    let object = PluginFeature::from_feature(&feature).unwrap();
    assert_eq!(object.to_feature().unwrap(), feature);
    map_state
        .read()
        .object_info
        .write()
        .upsert(MapObjectInfo::feature(
            feature,
            1,
            "me".into(),
            Vec::new(),
            true,
            0,
        ));
    host.refresh_map_objects();
    for (sent, expected) in [(None, Some(true)), (Some(false), Some(false))] {
        let mut json = serde_json::to_value(&object).unwrap();
        let geometry = json["geometry"].as_object_mut().unwrap();
        geometry.remove("outline");
        if let Some(sent) = sent {
            geometry.insert("outline".into(), sent.into());
        }
        let response = host.handle(PluginRequestEnvelope {
            request_id: "update".into(),
            session_id: Some(session_id),
            command: PluginCommand::UpdateMapObject {
                object: serde_json::from_value(json).unwrap(),
                expected_revision: None,
            },
        });
        assert!(response.ok, "{:?}", response.error);
        let Some(PluginResult::MapObject { object: updated }) = response.result else {
            panic!();
        };
        let super::PluginMapPayload::Feature { feature } = &updated.payload else {
            panic!();
        };
        let PluginGeometry::MilSymbol { outline, .. } = &feature.geometry else {
            panic!();
        };
        assert_eq!(*outline, expected);
    }
    let _ = std::fs::remove_dir_all(directory);
}
