//! Periodic map maintenance for map controller.

use super::{
    ControllerResult, FeatureReceiver, MaintenanceInput, Map, MapController, MapError,
    MapObjectPayload, RenderEvent,
};
use crate::map::renderer::RenderReceiver as _;
impl MapController {
    pub(super) fn handle_maintenance(
        &mut self,
        map: &mut Map,
        event: MaintenanceInput,
    ) -> Result<ControllerResult, MapError> {
        match event {
            MaintenanceInput::ClearLocalMapObjects => {
                let objects = self.local_map_store.objects();
                self.local_restore.clear();
                let removed = self.local_map_store.clear();
                self.discovery.request_server_history_reset();
                let mut result = ControllerResult {
                    map_changed: false,
                    ui_changed: removed > 0,
                };
                for info in objects {
                    let current = match info.payload {
                        MapObjectPayload::Feature(_) => {
                            self.remove_feature(map, info.object_id.clone(), true)?
                        }
                        MapObjectPayload::Pli(_) => {
                            let render = self.renderer.write().render(
                                map,
                                &self.map_state,
                                RenderEvent::RemovePli {
                                    uid: info.object_id.clone(),
                                },
                            )?;
                            ControllerResult {
                                map_changed: render.map_changed,
                                ui_changed: true,
                            }
                        }
                        MapObjectPayload::SelfMarker(_) => ControllerResult::unchanged(),
                    };
                    result.merge(current);
                    self.map_state
                        .read()
                        .object_info
                        .write()
                        .remove(&info.object_id);
                }
                let state = self.map_state.read();
                state.routes.write().clear();
                state.route_history.queue();
                state.selected_features.write().clear();
                *state.selection_screen_position.write() = None;
                *state.selection_coordinates.write() = None;
                *state.pending_selection_position.write() = None;
                log::info!("Cleared {removed} locally stored map objects");
                Ok(result)
            }
            MaintenanceInput::RefreshDisplayScale => {
                let render = self.renderer.write().render(
                    map,
                    &self.map_state,
                    RenderEvent::RefreshDisplayScale,
                )?;
                Ok(ControllerResult {
                    map_changed: render.map_changed,
                    ui_changed: render.map_changed,
                })
            }
            MaintenanceInput::PublishPliAppearance => {
                let gps = self.map_state.read().current_gps.read().clone();
                if let Some(gps) = gps {
                    self.last_pli_location = None;
                    self.queue_pli_appearance(&gps);
                }
                Ok(ControllerResult {
                    map_changed: false,
                    ui_changed: true,
                })
            }
        }
    }
}
