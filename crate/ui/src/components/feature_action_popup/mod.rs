use eframe::egui::ahash::HashSet;
use std::sync::Arc;

use eframe::egui::{Align2, Button, Ui, Window};
use felrax_core::plugin::bus::PluginBus;
use galileo::Map;
use galileo::layer::FeatureId;

use crate::{
    components::UiStateHandle,
    overlay::{LayerType, SelfPlacedHandle, layer::LayerManager, selection::SelectionItemsHandle},
    util::plugin::{PluginFeatureIndex, feature_removed_envelope},
};

pub struct FeatureActionPopup {
    menu_state: UiStateHandle,
    selection_items: SelectionItemsHandle,
    layer_manager: LayerManager,
}

impl FeatureActionPopup {
    pub fn new(
        menu_state: UiStateHandle,
        selection_items: SelectionItemsHandle,
        layer_manager: LayerManager,
    ) -> Self {
        Self {
            menu_state,
            selection_items,
            layer_manager,
        }
    }

    pub fn show(
        self,
        ui: &mut Ui,
        map: &mut Map,
        plugin_index: &mut PluginFeatureIndex,
        deleted_uids: &mut HashSet<String>,
        self_placed: &SelfPlacedHandle,
        plugin_bus: Option<&Arc<PluginBus>>,
        device_uid: &str,
    ) {
        if !self.menu_state.read().show_feature_action
            || self.menu_state.read().show_draw_selection
            || self.menu_state.read().show_marker_selection
        {
            return;
        }

        Window::new("Features")
            .collapsible(false)
            .resizable(false)
            .default_width(300.0)
            .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ui.ctx(), |ui| {
                let mut menu = self.menu_state.write();

                let entries: Vec<(FeatureId, LayerType)> = self
                    .selection_items
                    .read()
                    .iter()
                    .map(|(k, v)| (k.clone(), *v))
                    .collect();

                ui.vertical(|ui| {
                    if entries.is_empty() {
                        ui.label("No features");
                        menu.show_feature_action = false;
                        return;
                    }

                    for (fid, layer_type) in entries {
                        ui.horizontal(|ui| {
                            ui.label(format!("{:?}", fid));
                            ui.separator();
                            if ui.add(Button::new("Delete")).clicked() {
                                // Check if self-placed (FeatureId a+' uid map)
                                let self_uid = self_placed.write().remove(&fid);

                                if let Some(ref uid) = self_uid {
                                    // Self-placed: broadcast removal to all peers
                                    if let Some(bus) = plugin_bus {
                                        for group_id in bus.device().active_send_groups() {
                                            bus.publish_event(feature_removed_envelope(
                                                device_uid, uid, group_id,
                                            ));
                                        }
                                    }
                                    // Also add to deleted_uids as guard against replay
                                    deleted_uids.insert(uid.clone());
                                } else if let Some(uid) = plugin_index.remove_by_feature_id(fid) {
                                    // Network-received feature: only delete locally
                                    deleted_uids.insert(uid);
                                }

                                match layer_type {
                                    LayerType::Draw => {
                                        if let Some(draw_layer) =
                                            self.layer_manager.state().read().draw_layer.clone()
                                        {
                                            let mut l = draw_layer.write();
                                            l.features_mut().remove(fid);
                                            l.update_feature(fid);
                                        }
                                    }
                                    LayerType::Marker => {
                                        if let Some(marker_layer) =
                                            self.layer_manager.state().read().marker_layer.clone()
                                        {
                                            let mut l = marker_layer.write();
                                            l.features_mut().remove(fid);
                                            l.update_feature(fid);
                                        }
                                    }
                                }
                                self.selection_items.write().remove(&fid);
                                map.redraw();
                            }
                        });
                    }

                    if ui.button("Close").clicked() {
                        menu.show_feature_action = false;
                    }
                });
            });
    }
}
