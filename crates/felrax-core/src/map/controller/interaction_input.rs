//! Map interaction input handling for map controller.

use super::{ControllerResult, InteractionInput, Map, MapController, MapError, RenderEvent};
use crate::map::renderer::{FeatureSource, RenderReceiver as _};
use crate::map::{MapFocusViewport, focus_map_object, focus_map_position, map_focus_screen_center};

impl MapController {
    pub(super) fn handle_interaction(
        &mut self,
        map: &mut Map,
        event: InteractionInput,
    ) -> Result<ControllerResult, MapError> {
        match event {
            InteractionInput::HitTestAndSelect {
                screen_position,
                coordinates,
                self_uid,
                enqueued_at,
                empty_click_context,
                add_menu_on_empty,
            } => {
                let queue_delay = enqueued_at.elapsed();
                if queue_delay >= web_time::Duration::from_millis(50) {
                    log::warn!(
                        "Map selection waited in runtime queue for {}ms",
                        queue_delay.as_millis()
                    );
                }
                let hit_test_started = web_time::Instant::now();
                let Some(renderer) = self.renderer.try_read() else {
                    log::warn!(
                        "Map selection hit-test reached the controller outside the deferred dispatcher path"
                    );
                    return Ok(ControllerResult::unchanged());
                };
                let uids = renderer.features_at_screen_position(map, screen_position, &self_uid);
                drop(renderer);
                let hit_test_elapsed = hit_test_started.elapsed();
                if hit_test_elapsed >= web_time::Duration::from_millis(20) {
                    log::warn!(
                        "Slow map selection hit-test hits={} elapsed_ms={}",
                        uids.len(),
                        hit_test_elapsed.as_millis()
                    );
                }
                if uids.is_empty() {
                    log::debug!("Deferred map selection hit-test found no objects");
                    if add_menu_on_empty && let Some(context) = empty_click_context {
                        return self
                            .handle_interaction(map, InteractionInput::OpenAddMenu { context });
                    }
                    return self.handle_interaction(
                        map,
                        InteractionInput::ClearSelectionFromMap {
                            context: empty_click_context,
                        },
                    );
                }
                log::debug!(
                    "Deferred map selection hit-test found {} object(s)",
                    uids.len()
                );
                self.handle_interaction(
                    map,
                    InteractionInput::Select {
                        uids,
                        screen_position,
                        coordinates,
                    },
                )
            }
            InteractionInput::Select {
                uids,
                screen_position,
                coordinates,
            } => {
                log::trace!(
                    "Applying map selection uids={uids:?}, screen_position={screen_position:?}"
                );
                let (focus_available, details_busy, mut map_changed) = if uids.len() == 1 {
                    match self.selection.object_info.try_read() {
                        Some(objects) => {
                            let info = objects.get(&uids[0]);
                            if let Some(info) = info {
                                focus_map_object(map, info, Some(16.0), MapFocusViewport::Panel);
                            }
                            (info.is_some(), false, info.is_some())
                        }
                        None => (false, true, false),
                    }
                } else {
                    (false, false, false)
                };
                *self.selection.selected_features.write() = uids;
                let fallback_focus = details_busy.then_some(coordinates).flatten();
                let menu_position = if focus_available || fallback_focus.is_some() {
                    let size = map.view().size();
                    map_focus_screen_center(size.width(), size.height(), MapFocusViewport::Panel)
                } else {
                    screen_position
                };
                *self.selection.selection_screen_position.write() = Some(menu_position);
                *self.selection.selection_coordinates.write() = coordinates;
                *self.selection.pending_selection_position.write() = None;

                if let Some((latitude, longitude)) = fallback_focus {
                    focus_map_position(
                        map,
                        latitude,
                        longitude,
                        Some(16.0),
                        MapFocusViewport::Panel,
                    );
                    map_changed = true;
                }

                Ok(ControllerResult {
                    map_changed,
                    ui_changed: true,
                })
            }

            InteractionInput::ClearSelection => {
                log::trace!("Clearing map selection");
                self.selection.selected_features.write().clear();
                *self.selection.selection_screen_position.write() = None;
                *self.selection.selection_coordinates.write() = None;
                *self.selection.pending_selection_position.write() = None;

                Ok(ControllerResult {
                    map_changed: false,
                    ui_changed: true,
                })
            }

            InteractionInput::ClearSelectionFromMap { context } => {
                log::trace!("Clearing map selection after empty map click");
                if let Some(context) = context {
                    *self.selection.empty_map_click.write() = Some(context);
                }
                self.selection.selected_features.write().clear();
                *self.selection.selection_screen_position.write() = None;
                *self.selection.selection_coordinates.write() = None;
                *self.selection.pending_selection_position.write() = None;

                Ok(ControllerResult {
                    map_changed: false,
                    ui_changed: true,
                })
            }

            InteractionInput::OpenAddMenu { context } => {
                self.selection.selected_features.write().clear();
                *self.selection.selection_screen_position.write() = None;
                *self.selection.selection_coordinates.write() = None;
                *self.selection.pending_selection_position.write() = None;
                *self.selection.add_menu_request.write() = Some(context);
                Ok(ControllerResult {
                    map_changed: false,
                    ui_changed: true,
                })
            }

            InteractionInput::SetDraftPoints {
                points,
                connect_draft_points,
                graphic,
            } => {
                self.renderer.write().render(
                    map,
                    &self.map_state,
                    RenderEvent::SetDraftPoints {
                        points,
                        connect_draft_points,
                        graphic,
                    },
                )?;

                Ok(ControllerResult {
                    map_changed: true,
                    ui_changed: false,
                })
            }

            InteractionInput::SetDraftPreview { feature } => {
                self.renderer.write().render(
                    map,
                    &self.map_state,
                    RenderEvent::SetDraftPreview { feature },
                )?;

                Ok(ControllerResult {
                    map_changed: true,
                    ui_changed: false,
                })
            }

            InteractionInput::PreviewFeature { feature } => {
                let is_on_map = {
                    let state = self.map_state.read();
                    state.object_info.read().get(&feature.uid).is_some()
                        && !state.hidden_feature_uids.read().contains(&feature.uid)
                };
                if !is_on_map {
                    return Ok(ControllerResult::unchanged());
                }
                let render = self.renderer.write().render(
                    map,
                    &self.map_state,
                    RenderEvent::AddFeature {
                        feature: *feature,
                        source: FeatureSource::Local,
                    },
                )?;

                Ok(ControllerResult {
                    map_changed: render.map_changed,
                    ui_changed: false,
                })
            }

            InteractionInput::ClearDraftPoints => {
                self.renderer.write().render(
                    map,
                    &self.map_state,
                    RenderEvent::ClearDraftPoints,
                )?;

                Ok(ControllerResult {
                    map_changed: true,
                    ui_changed: false,
                })
            }
        }
    }
}
