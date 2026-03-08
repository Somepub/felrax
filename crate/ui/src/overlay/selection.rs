use crate::components::UiStateHandle;
use crate::overlay::LayerType;
use crate::overlay::OverlayHandle;
use eframe::egui::ahash::{HashMap, HashMapExt as _};
use galileo::Map;
use galileo::control::{EventPropagation, UserEvent, UserEventHandler};
use galileo::layer::FeatureId;
use log::debug;
use parking_lot::RwLock;
use std::sync::Arc;

pub type SelectionItemsHandle = Arc<RwLock<HashMap<FeatureId, LayerType>>>;

pub fn create_selection_handler(
    menu_state: UiStateHandle,
    overlay_state: OverlayHandle,
) -> impl UserEventHandler {
    move |ev: &UserEvent, map: &mut Map| {
        let UserEvent::Click(_, event) = ev else {
            return EventPropagation::Propagate;
        };

        let Some(position) = map.view().screen_to_map(event.screen_pointer_position) else {
            return EventPropagation::Stop;
        };

        let overlay = overlay_state.read();
        if overlay
            .pli
            .read()
            .handle_bubble_click(map, event.screen_pointer_position, &overlay.chat)
        {
            return EventPropagation::Stop;
        }

        debug!("Clicked at position: {:?}", position);

        let (layer_manager, selection_items_handle) = {
            let overlay = overlay_state.read();
            (
                overlay.layer_manager.clone(),
                overlay.selection_items.clone(),
            )
        };

        let tol = map.view().resolution() * 7.0;
        let mut found: HashMap<FeatureId, LayerType> = HashMap::new();
        debug!("Searching for features within tolerance: {}", tol);

        if let Some(draw_layer) = layer_manager.state().read().draw_layer.clone() {
            let read = draw_layer.read();
            for (id, _feat) in read.get_features_at(&position, tol) {
                found.insert(id, LayerType::Draw);
            }
        }

        if let Some(marker_layer) = layer_manager.state().read().marker_layer.clone() {
            let read = marker_layer.read();
            for (id, _feat) in read.get_features_at(&position, tol) {
                found.insert(id, LayerType::Marker);
            }
        }

        debug!("Found features: {:?}", found);
        if !found.is_empty() {
            let mut items = selection_items_handle.write();
            items.clear();
            items.extend(found.into_iter());
            menu_state.write().show_feature_action = true;
            debug!("Show feature action");
            return EventPropagation::Stop;
        }

        EventPropagation::Propagate
    }
}
