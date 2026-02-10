use std::sync::mpsc::Receiver;

use eframe::egui::Context;
use felrax_core::{device::Device, gps::GpsLocation, plugin::bus::PluginBus};
use galileo_egui::EguiMapState;
use log::{debug, error};
use parking_lot::RwLock;

use crate::{
    components::Toast,
    overlay::{OverlayHandle, marker::feature_added_pli},
    update_draw_outline,
    util::plugin::{PluginFeatureIndex, apply_plugin_command},
};

pub trait PollingAccess {
    fn with_plugin_ctx<R>(
        &mut self,
        f: impl FnOnce(
            Option<&PluginBus>,
            &OverlayHandle,
            &mut EguiMapState,
            &mut PluginFeatureIndex,
            &Device,
        ) -> R,
    ) -> R;

    fn with_gps_ctx<R>(
        &mut self,
        f: impl FnOnce(
            Option<&PluginBus>,
            &Device,
            &OverlayHandle,
            &Receiver<GpsLocation>,
            &mut Option<RwLock<GpsLocation>>,
        ) -> R,
    ) -> R;
}

pub fn poll_and_schedule<A: PollingAccess>(ctx: &Context, ui: &mut A) {
    let (plugin_changed, res) = ui.with_plugin_ctx(
        |plugin_bus, overlay_state, map_state, plugin_index, device| {
            let changed = match plugin_bus {
                Some(bus) => poll_plugin_cmd(bus, overlay_state, map_state, plugin_index, device),
                None => false,
            };

            let res = map_state.map().view().resolution();
            (changed, res)
        },
    );

    let (gps_changed, outline_changed) =
        ui.with_gps_ctx(|plugin_bus, device, overlay_state, gps_rx, current_gps| {
            let gps_changed = poll_gps(plugin_bus, device, overlay_state, gps_rx, current_gps);
            let outline_changed = update_draw_outline(overlay_state, res);
            (gps_changed, outline_changed)
        });

    let need_redraw = plugin_changed || gps_changed || outline_changed;
    let need_repaint = need_redraw;

    if need_redraw {
        ui.with_plugin_ctx(|_, _, map_state, _, _| {
            map_state.request_redraw();
        });
    }

    if need_repaint {
        ctx.request_repaint();
    }
}

pub fn poll_gps(
    plugin_bus: Option<&PluginBus>,
    device: &Device,
    overlay_state: &OverlayHandle,
    gps_rx: &Receiver<GpsLocation>,
    current_gps: &mut Option<RwLock<GpsLocation>>,
) -> bool {
    let loc = match gps_rx.try_iter().last() {
        Some(v) => v,
        None => return false,
    };

    let self_marker = {
        let overlay = overlay_state.read();
        overlay.self_marker.clone()
    };

    self_marker.write().update_my_position(
        loc.latitude,
        loc.longitude,
        loc.heading_deg.unwrap_or(0.0),
    );

    match current_gps {
        Some(gps_arc) => {
            *gps_arc.write() = loc.clone();
        }
        None => {
            *current_gps = Some(RwLock::new(loc.clone()));
        }
    }

    if let Some(bus) = plugin_bus {
        let env = feature_added_pli(
            &device.uid,
            &device.uid,
            loc.latitude,
            loc.longitude,
            device.callsign.clone(),
            device.callsign.clone(),
        );

        bus.publish_event(env);
    }

    true
}

pub fn poll_plugin_cmd(
    plugin_bus: &PluginBus,
    overlay_state: &OverlayHandle,
    map_state: &mut EguiMapState,
    plugin_index: &mut PluginFeatureIndex,
    device: &Device,
) -> bool {
    let layer_manager = {
        let overlay = overlay_state.read();
        overlay.layer_manager.clone()
    };

    let mut changed = false;

    while let Some(env) = plugin_bus.try_recv_command() {
        debug!("Received plugin command: {:?}", env);
        match apply_plugin_command(
            &layer_manager,
            map_state.map_mut(),
            plugin_index,
            overlay_state,
            env,
            device,
        ) {
            Ok(_) => changed = true,
            Err(e) => {
                error!("Failed to process plugin command: {}", e);
                Toast::error(&e.to_string());
            }
        }
    }

    changed
}
