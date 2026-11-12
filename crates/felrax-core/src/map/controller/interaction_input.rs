//! Map interaction input handling for map controller.

use super::*;
use crate::map::{MapFocusViewport, focus_map_object, map_focus_screen_center};

impl MapController {
    pub(super) fn handle_interaction(
        &mut self,
        map: &mut Map,
        event: InteractionInput,
    ) -> Result<ControllerResult, MapError> {
        match event {
            InteractionInput::Select {
                uids,
                screen_position,
                coordinates,
            } => {
                log::trace!(
                    "Applying map selection uids={uids:?}, screen_position={screen_position:?}"
                );
                let state = self.map_state.read();
                let focus = if uids.len() == 1 {
                    state.object_info.read().get(&uids[0]).cloned()
                } else {
                    None
                };
                let center = focus.as_ref().and_then(MapObjectInfo::focus_position);
                *state.selected_features.write() = uids;
                let menu_position = if center.is_some() {
                    let size = map.view().size();
                    map_focus_screen_center(size.width(), size.height(), MapFocusViewport::Panel)
                } else {
                    screen_position
                };
                *state.selection_screen_position.write() = Some(menu_position);
                *state.selection_coordinates.write() = coordinates;

                let map_changed = if let Some(info) = focus {
                    focus_map_object(map, &info, Some(16.0), MapFocusViewport::Panel);
                    true
                } else {
                    false
                };

                Ok(ControllerResult {
                    map_changed,
                    ui_changed: true,
                })
            }

            InteractionInput::ClearSelection => {
                log::trace!("Clearing map selection");
                let state = self.map_state.read();
                state.selected_features.write().clear();
                *state.selection_screen_position.write() = None;
                *state.selection_coordinates.write() = None;

                Ok(ControllerResult {
                    map_changed: false,
                    ui_changed: true,
                })
            }

            InteractionInput::ClearSelectionFromMap { context } => {
                log::trace!("Clearing map selection after empty map click");
                let state = self.map_state.read();
                if let Some(context) = context {
                    state.mark_empty_map_clicked(context);
                }
                state.selected_features.write().clear();
                *state.selection_screen_position.write() = None;
                *state.selection_coordinates.write() = None;

                Ok(ControllerResult {
                    map_changed: false,
                    ui_changed: true,
                })
            }

            InteractionInput::OpenAddMenu { context } => {
                let state = self.map_state.read();
                state.selected_features.write().clear();
                *state.selection_screen_position.write() = None;
                *state.selection_coordinates.write() = None;
                *state.add_menu_request.write() = Some(context);
                Ok(ControllerResult {
                    map_changed: false,
                    ui_changed: true,
                })
            }

            InteractionInput::SetDraftPoints {
                points,
                connect_draft_points,
                graphic_sidc,
                graphic_label,
                graphic_stroke,
                graphic_fill,
                graphic_stroke_width,
            } => {
                self.renderer.write().render(
                    map,
                    &self.map_state,
                    RenderEvent::SetDraftPoints {
                        points,
                        connect_draft_points,
                        draft_graphic_sidc: graphic_sidc,
                        draft_graphic_label: graphic_label,
                        draft_graphic_stroke: graphic_stroke,
                        draft_graphic_fill: graphic_fill,
                        draft_graphic_stroke_width: graphic_stroke_width,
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
