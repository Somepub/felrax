use std::sync::mpsc::Receiver;

use eframe::egui::{Context, ahash::HashSet};
use felrax_core::felrax_message::WebRtcSignalType;
use felrax_core::map::OverlayHandle;
use felrax_core::{device::Device, gps::GpsLocation, plugin::bus::PluginBus};
use galileo_egui::EguiMapState;
use log::{debug, error};
use parking_lot::RwLock;

use crate::{
    components::Toast,
    components::camera::CameraFeedPanel,
    util::plugin::{PluginFeatureIndex, apply_plugin_command},
};

pub fn poll_and_schedule(
    ctx: &Context,
    overlay_state: &OverlayHandle,
    plugin_bus: Option<&PluginBus>,
    map_state: &mut EguiMapState,
    plugin_index: &mut PluginFeatureIndex,
    device: &Device,
    deleted_uids: &mut HashSet<String>,
    gps_rx: &Receiver<GpsLocation>,
    current_gps: &mut Option<RwLock<GpsLocation>>,
    camera_feed: &mut CameraFeedPanel,
) {
    let plugin_changed = poll_plugin_cmd_if_available(
        plugin_bus,
        overlay_state,
        map_state,
        plugin_index,
        device,
        deleted_uids,
    );

    let pli_changed = {
        let pli = overlay_state.read().pli.clone();
        pli.write().tick()
    };
    let plugin_changed = plugin_changed || pli_changed;

    let gps_changed = poll_gps(overlay_state, gps_rx, current_gps);
    let camera_changed = poll_camera(ctx, overlay_state, camera_feed);

    let need_redraw = plugin_changed || gps_changed || camera_changed;

    if need_redraw {
        map_state.request_redraw();
    }

    if need_redraw {
        ctx.request_repaint();
    }
}

pub fn poll_camera(
    ctx: &Context,
    overlay_state: &OverlayHandle,
    camera_feed: &mut CameraFeedPanel,
) -> bool {
    let announces: Vec<_> = overlay_state
        .read()
        .active_streams
        .values()
        .cloned()
        .collect();
    for sa in &announces {
        let callsign = overlay_state
            .read()
            .pli
            .read()
            .entries
            .get(&sa.stream_uid)
            .map(|e| e.callsign.clone())
            .unwrap_or_else(|| sa.stream_uid.clone());
        camera_feed.receive.set_callsign(&sa.stream_uid, &callsign);
        camera_feed.receive.upsert_stream(sa);
        if !sa.active {
            overlay_state.write().active_streams.remove(&sa.stream_uid);
        }
    }

    let signals = std::mem::take(&mut overlay_state.write().pending_iroh_signals);
    for sig in signals {
        if sig.r#type != WebRtcSignalType::Offer as i32 {
            continue;
        }
        let ticket_bytes = match base64::Engine::decode(
            &base64::engine::general_purpose::STANDARD,
            sig.payload.as_bytes(),
        ) {
            Ok(b) => b,
            Err(e) => {
                log::error!("IROH decode failed: {e}");
                continue;
            }
        };
        camera_feed
            .receive
            .on_iroh_offer(ticket_bytes, &sig.from_uid, &sig.from_uid);
    }

    let preview_active = camera_feed.poll_preview(ctx);
    let stream_active = camera_feed.receive.poll_frames(ctx)
        || preview_active
        || !camera_feed.receive.streams_empty();
    camera_feed.receive.tick_removals();

    stream_active
}

fn poll_plugin_cmd_if_available(
    plugin_bus: Option<&PluginBus>,
    overlay_state: &OverlayHandle,
    map_state: &mut EguiMapState,
    plugin_index: &mut PluginFeatureIndex,
    device: &Device,
    deleted_uids: &mut HashSet<String>,
) -> bool {
    match plugin_bus {
        Some(bus) => poll_plugin_cmd(
            bus,
            overlay_state,
            map_state,
            plugin_index,
            device,
            deleted_uids,
        ),
        None => false,
    }
}

pub fn poll_gps(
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

    true
}

pub fn poll_plugin_cmd(
    plugin_bus: &PluginBus,
    overlay_state: &OverlayHandle,
    map_state: &mut EguiMapState,
    plugin_index: &mut PluginFeatureIndex,
    device: &Device,
    deleted_uids: &mut HashSet<String>,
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
            deleted_uids,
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
