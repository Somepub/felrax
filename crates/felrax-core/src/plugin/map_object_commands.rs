//! Map object commands handling for the plugin system.

use super::{
    OwnedObject, PluginError, PluginFeature, PluginGeometry, PluginHost, PluginMapObject,
    PluginMapPayload, PluginObjectPersistence, PluginResult, PublicationOperation, capability,
    context, namespaced_id, namespaced_or_absolute_id, parse_group_id, plugin_error, require,
};
use crate::{
    group::display_group_id, map::FeatureInput, network::bus::PublishObserver,
    text::normalize_feature_text, time::now_ts,
};
use std::collections::BTreeSet;

impl PluginHost {
    pub(super) fn list_map_objects(
        &self,
        capabilities: &BTreeSet<String>,
    ) -> Result<PluginResult, PluginError> {
        require(capabilities, capability::MAP_OBJECTS_READ)?;
        Ok(PluginResult::MapObjects {
            objects: self.state.lock().objects.values().cloned().collect(),
        })
    }

    pub(super) fn create_map_object(
        &self,
        session_id: u64,
        plugin_id: &str,
        request_id: &str,
        capabilities: &BTreeSet<String>,
        mut object: PluginFeature,
        persistence: PluginObjectPersistence,
    ) -> Result<PluginResult, PluginError> {
        require(capabilities, capability::MAP_OBJECTS_WRITE_OWN)?;
        let trusted_ui = capabilities.contains(capability::WEB_UI);
        if !trusted_ui {
            object.id = namespaced_id(plugin_id, &object.id)?;
        }
        let mut feature = object.to_feature()?;
        normalize_feature_text(&mut feature);
        let object = PluginFeature::from_feature(&feature)?;
        let timestamp = now_ts().seconds.max(0) as u64;
        let sender_uid = self.profile_store.profile().read().identity.uid.clone();
        let snapshot = PluginMapObject {
            id: feature.uid.clone(),
            revision: 1,
            created_at: timestamp,
            updated_at: timestamp,
            received_at: timestamp,
            sender_uid,
            groups: Vec::new(),
            internal: true,
            owner_plugin_id: (!trusted_ui).then(|| plugin_id.to_owned()),
            payload: PluginMapPayload::Feature { feature: object },
        };
        if !trusted_ui {
            let mut state = self.state.lock();
            if state.objects.contains_key(&feature.uid) || state.owners.contains_key(&feature.uid) {
                return Err(plugin_error(
                    "objectAlreadyExists",
                    "map object ID already exists",
                ));
            }
            state.owners.insert(
                feature.uid.clone(),
                OwnedObject {
                    plugin_id: plugin_id.to_owned(),
                    session_id,
                    persistence,
                },
            );
            state
                .pending_context
                .insert(feature.uid.clone(), context(plugin_id, request_id));
            self.dispatcher.dispatch_feature(FeatureInput::AddPlugin {
                feature,
                owner_plugin_id: plugin_id.to_owned(),
                persistent: persistence == PluginObjectPersistence::Persistent,
            });
        } else {
            self.state
                .lock()
                .pending_context
                .insert(feature.uid.clone(), context(plugin_id, request_id));
            self.dispatcher
                .dispatch_feature(FeatureInput::Add { feature });
        }
        Ok(PluginResult::MapObject {
            object: Box::new(snapshot),
        })
    }

    pub(super) fn update_map_object(
        &self,
        plugin_id: &str,
        request_id: &str,
        capabilities: &BTreeSet<String>,
        mut object: PluginFeature,
        expected_revision: Option<u64>,
    ) -> Result<PluginResult, PluginError> {
        object.id = self.resolve_object_id(plugin_id, &object.id);
        self.authorize_object_write(plugin_id, capabilities, &object.id, expected_revision)?;
        self.require_publish_for_shared_object(capabilities, &object.id)?;
        let previous = self.state.lock().objects.get(&object.id).cloned();
        if !capabilities.contains(capability::WEB_UI)
            && let PluginGeometry::MilSymbol { outline, .. } = &mut object.geometry
            && outline.is_none()
            && let Some(PluginMapPayload::Feature { feature: stored }) =
                previous.as_ref().map(|previous| &previous.payload)
            && let PluginGeometry::MilSymbol {
                outline: stored, ..
            } = &stored.geometry
        {
            *outline = *stored;
        }
        let mut feature = object.to_feature()?;
        normalize_feature_text(&mut feature);
        let snapshot = previous
            .map(|mut previous| {
                previous.revision = previous.revision.saturating_add(1);
                previous.updated_at = now_ts().seconds.max(0) as u64;
                previous.payload = PluginMapPayload::Feature {
                    feature: PluginFeature::from_feature(&feature).unwrap_or(object),
                };
                previous
            })
            .ok_or_else(|| plugin_error("objectNotFound", "map object does not exist"))?;
        self.state
            .lock()
            .pending_context
            .insert(feature.uid.clone(), context(plugin_id, request_id));
        self.dispatcher
            .dispatch_feature(FeatureInput::Update { feature });
        Ok(PluginResult::MapObject {
            object: Box::new(snapshot),
        })
    }

    pub(super) fn remove_map_object(
        &self,
        plugin_id: &str,
        request_id: &str,
        capabilities: &BTreeSet<String>,
        id: String,
        expected_revision: Option<u64>,
    ) -> Result<PluginResult, PluginError> {
        let id = self.resolve_object_id(plugin_id, &id);
        self.authorize_object_write(plugin_id, capabilities, &id, expected_revision)?;
        self.require_publish_for_shared_object(capabilities, &id)?;
        self.state
            .lock()
            .pending_context
            .insert(id.clone(), context(plugin_id, request_id));
        self.dispatcher
            .dispatch_feature(FeatureInput::Remove { uid: id });
        Ok(PluginResult::Accepted)
    }

    pub(super) fn publish_map_object(
        &self,
        plugin_id: &str,
        request_id: &str,
        capabilities: &BTreeSet<String>,
        id: String,
        groups: Vec<String>,
    ) -> Result<PluginResult, PluginError> {
        require(capabilities, capability::MAP_OBJECTS_PUBLISH)?;
        let id = self.resolve_object_id(plugin_id, &id);
        self.authorize_object_write(plugin_id, capabilities, &id, None)?;
        let groups = groups
            .iter()
            .map(|group| parse_group_id(group))
            .collect::<Result<BTreeSet<_>, _>>()?;
        if groups.is_empty() {
            return Err(plugin_error(
                "invalidGroups",
                "at least one Group is required",
            ));
        }
        let profile = self.profile_store.profile();
        let profile = profile.read();
        if let Some(group) = groups
            .iter()
            .find(|group| profile.groups.send_group(**group).is_none())
        {
            return Err(plugin_error(
                "groupUnavailable",
                format!(
                    "Group {} does not exist or is not enabled for sending",
                    display_group_id(*group)
                ),
            ));
        }
        drop(profile);
        let operation_id = uuid::Uuid::new_v4().to_string();
        let event_context = context(plugin_id, request_id);
        {
            let mut state = self.state.lock();
            state
                .pending_context
                .insert(id.clone(), event_context.clone());
            state.publication_operations.insert(
                operation_id.clone(),
                PublicationOperation {
                    context: event_context,
                    pending_groups: groups.clone(),
                },
            );
        }
        let publication = PublishObserver::new(
            operation_id.clone(),
            id.clone(),
            self.publication_tx.clone(),
        );
        let accepted = self.dispatcher.dispatch_feature(FeatureInput::Share {
            uid: id.clone(),
            groups: groups.into_iter().collect(),
            publication: Some(publication),
        });
        if !accepted {
            let mut state = self.state.lock();
            state.publication_operations.remove(&operation_id);
            state.pending_context.remove(&id);
            return Err(plugin_error(
                "dispatcherUnavailable",
                "core map dispatcher is unavailable",
            ));
        }
        Ok(PluginResult::PublishAccepted { operation_id })
    }

    fn authorize_object_write(
        &self,
        plugin_id: &str,
        capabilities: &BTreeSet<String>,
        id: &str,
        expected_revision: Option<u64>,
    ) -> Result<(), PluginError> {
        let state = self.state.lock();
        let object = state
            .objects
            .get(id)
            .ok_or_else(|| plugin_error("objectNotFound", "map object does not exist"))?;
        if let Some(expected) = expected_revision
            && object.revision != expected
        {
            return Err(plugin_error(
                "revisionConflict",
                format!(
                    "expected revision {expected}, current revision {}",
                    object.revision
                ),
            ));
        }
        let owns = state
            .owners
            .get(id)
            .is_some_and(|owner| owner.plugin_id == plugin_id);
        if owns && capabilities.contains(capability::MAP_OBJECTS_WRITE_OWN) {
            return Ok(());
        }
        require(capabilities, capability::MAP_OBJECTS_WRITE_ANY)
    }

    fn resolve_object_id(&self, plugin_id: &str, id: &str) -> String {
        if self.state.lock().objects.contains_key(id) {
            id.to_owned()
        } else {
            namespaced_or_absolute_id(plugin_id, id)
        }
    }

    fn require_publish_for_shared_object(
        &self,
        capabilities: &BTreeSet<String>,
        id: &str,
    ) -> Result<(), PluginError> {
        let shared = self
            .state
            .lock()
            .objects
            .get(id)
            .is_some_and(|object| !object.groups.is_empty());
        if shared {
            require(capabilities, capability::MAP_OBJECTS_PUBLISH)?;
        }
        Ok(())
    }
}
