use super::{Entry, State, TerrainScene, apply_details, runtime, source};
use galileo::{
    MapView,
    layer::scene_layer::{SceneLayer, SceneModel, ScenePose, TerrainGrid},
    tile_schema::TileIndex,
};
use galileo_types::cartesian::Rect;
use std::{
    collections::HashSet,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::task::AbortHandle;

const MAX_REQUESTS: usize = if cfg!(target_os = "android") { 4 } else { 8 };
const MAX_ENTRIES: usize = if cfg!(target_os = "android") { 32 } else { 64 };
const RETRY_DELAY: Duration = Duration::from_secs(30);

pub(super) struct Request {
    id: u64,
    abort: AbortHandle,
    models: bool,
}

enum Work {
    Ground(Option<Arc<super::imagery::ImagerySource>>),
    Models(TerrainGrid),
}

enum Loaded {
    Ground(SceneLayer),
    Models(Vec<(u64, SceneModel, ScenePose)>),
}

pub(super) fn cancel_all(state: &mut State) {
    for entry in state.entries.values_mut() {
        if let Some(request) = entry.request.take() {
            request.abort.abort();
        }
    }
}

pub(super) fn prepare(scene: &TerrainScene, view: &MapView) {
    let visible = scene.visible(view);
    let visible_set: HashSet<_> = visible.iter().copied().collect();
    let mut state = scene.state.lock();
    state.active = !visible.is_empty();
    for (index, entry) in &mut state.entries {
        if !visible_set.contains(index)
            && let Some(request) = entry.request.take()
        {
            request.abort.abort();
        }
    }
    let now = Instant::now();
    for index in &visible {
        if let Some(entry) = state.entries.get_mut(index) {
            entry.last_seen = now;
        }
    }
    let mut active = state
        .entries
        .values()
        .filter(|entry| entry.request.is_some())
        .count();
    let mut models_active = state
        .entries
        .values()
        .filter(|entry| entry.request.as_ref().is_some_and(|request| request.models))
        .count();
    // Ground takes priority, and model requests cannot consume every slot.
    for (models_phase, index) in [false, true]
        .into_iter()
        .flat_map(|phase| visible.iter().copied().map(move |index| (phase, index)))
    {
        if active >= MAX_REQUESTS {
            break;
        }
        if models_phase && index.z < 13 {
            continue;
        }
        if models_phase && models_active >= MAX_REQUESTS / 2 {
            break;
        }
        let work = match state.entries.get(&index) {
            Some(entry)
                if entry.request.is_some() || entry.retry.is_some_and(|time| time > now) =>
            {
                continue;
            }
            Some(entry) if entry.models_loaded => continue,
            Some(_) if models_phase && !state.details[1] && !state.details[2] => continue,
            Some(entry) if entry.scene.is_some() != models_phase => continue,
            None if models_phase => continue,
            Some(entry) if entry.scene.is_some() => {
                let Some(grid) = entry
                    .scene
                    .as_ref()
                    .and_then(SceneLayer::terrain_surface)
                    .and_then(|surface| surface.grids().first().cloned())
                else {
                    continue;
                };
                Work::Models(grid)
            }
            _ => Work::Ground(state.imagery.clone()),
        };
        let Some(bounds) = scene.schema.tile_bbox(index.into_wrapping()) else {
            continue;
        };
        if state.entries.len() >= MAX_ENTRIES && !state.entries.contains_key(&index) {
            let oldest = state
                .entries
                .iter()
                .filter(|(key, entry)| !visible_set.contains(key) && entry.request.is_none())
                .min_by_key(|(_, entry)| entry.last_seen)
                .map(|(key, _)| *key);
            let Some(oldest) = oldest else { continue };
            state.entries.remove(&oldest);
            state.update_surface();
        }
        let id = state.next_request;
        state.next_request = state.next_request.wrapping_add(1);
        let abort = spawn(scene, index, bounds, id, work);
        let entry = state.entries.entry(index).or_insert(Entry {
            scene: None,
            request: None,
            models_loaded: false,
            retry: None,
            last_seen: now,
        });
        entry.request = Some(Request {
            id,
            abort,
            models: models_phase,
        });
        active += 1;
        models_active += usize::from(models_phase);
    }
}

fn spawn(scene: &TerrainScene, index: TileIndex, bounds: Rect, id: u64, work: Work) -> AbortHandle {
    let shared = scene.state.clone();
    runtime()
        .spawn(async move {
            let result = match work {
                Work::Ground(imagery) => source::load(index, bounds, imagery.as_deref())
                    .await
                    .map(Loaded::Ground),
                Work::Models(grid) => source::load_models(index, bounds, grid)
                    .await
                    .map(Loaded::Models),
            };
            let failed = result.is_err();
            let retry_at = failed.then(|| Instant::now() + RETRY_DELAY);
            let messenger = {
                let mut state = shared.lock();
                let details = state.details;
                let vector_base = state.vector_base;
                let Some(entry) = state.entries.get_mut(&index) else {
                    return;
                };
                if entry
                    .request
                    .as_ref()
                    .is_none_or(|request| request.id != id)
                {
                    return;
                }
                entry.request = None;
                entry.retry = retry_at;
                let mut ground_changed = false;
                match result {
                    Ok(Loaded::Ground(scene)) => {
                        apply_details(&scene, details, vector_base);
                        entry.scene = Some(scene);
                        ground_changed = true;
                    }
                    Ok(Loaded::Models(models)) => {
                        if let Some(scene) = &entry.scene {
                            for (id, model, pose) in models {
                                if let Err(error) = scene.set_model(id, Arc::new(model), pose) {
                                    log::debug!("Scene model {index:?}: {error}");
                                }
                            }
                            apply_details(scene, details, vector_base);
                        }
                        entry.models_loaded = true;
                    }
                    Err(error) => log::debug!("Terrain tile {index:?}: {error}"),
                }
                if ground_changed {
                    state.update_surface();
                }
                state.messenger.clone()
            };
            if let Some(messenger) = messenger {
                messenger.request_redraw();
            }
            if let Some(retry_at) = retry_at {
                let state = Arc::downgrade(&shared);
                drop(shared);
                tokio::time::sleep(RETRY_DELAY).await;
                let messenger = state.upgrade().and_then(|state| {
                    let state = state.lock();
                    (state.active
                        && state.entries.get(&index).and_then(|entry| entry.retry)
                            == Some(retry_at))
                    .then(|| state.messenger.clone())
                    .flatten()
                });
                if let Some(messenger) = messenger {
                    messenger.request_redraw();
                }
            }
        })
        .abort_handle()
}

#[cfg(test)]
mod tests {
    use super::{Entry, Request, TerrainScene, cancel_all};
    use galileo::tile_schema::TileIndex;
    use std::{future::pending, time::Instant};

    #[tokio::test]
    async fn cancellation_releases_all_pending_requests() {
        let scene = TerrainScene::new();
        let task = tokio::spawn(pending::<()>());
        {
            let mut state = scene.state.lock();
            state.entries.insert(
                TileIndex::new(1, 1, 2),
                Entry {
                    scene: None,
                    request: Some(Request {
                        id: 1,
                        abort: task.abort_handle(),
                        models: false,
                    }),
                    models_loaded: false,
                    retry: None,
                    last_seen: Instant::now(),
                },
            );
            cancel_all(&mut state);
            assert!(state.entries.values().all(|entry| entry.request.is_none()));
        }
        assert!(task.await.unwrap_err().is_cancelled());
    }
}
