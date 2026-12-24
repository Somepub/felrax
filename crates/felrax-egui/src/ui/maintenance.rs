//! UI maintenance work for the Felrax UI.

use super::app::FelraxUi;
use crate::ui::toast::{Toast, ToastAction};
use eframe::egui;
use felrax_core::group::discovery::pending_inbound_invites;
use web_time::{Duration, Instant};

#[cfg(not(target_arch = "wasm32"))]
use super::camera_polling;

#[cfg(not(target_arch = "wasm32"))]
use sysinfo::{Pid, ProcessesToUpdate, System};

const INVITE_POLL_INTERVAL: Duration = Duration::from_millis(500);

#[cfg(not(target_arch = "wasm32"))]
fn process_memory_label() -> String {
    let Ok(mut system) = System::new() else {
        return "n/a".to_owned();
    };
    let pid = Pid::from_u32(std::process::id());
    system.refresh_processes(ProcessesToUpdate::Some(&[pid]), false);
    system
        .process(pid)
        .map(|process| format!("{}B", process.memory()))
        .unwrap_or_else(|| "n/a".to_owned())
}

#[cfg(target_arch = "wasm32")]
fn process_memory_label() -> String {
    "n/a".to_owned()
}

impl FelraxUi {
    pub(crate) fn run_maintenance(&mut self, ctx: &egui::Context) -> u128 {
        let started_at = Instant::now();
        let mut stages = Vec::new();
        macro_rules! record_stage {
            ($name:literal, $stage:ident) => {
                let elapsed = $stage.elapsed().as_micros();
                if elapsed >= 5_000 {
                    stages.push(($name, elapsed));
                }
            };
        }
        let stage_started_at = Instant::now();
        #[cfg(not(target_arch = "wasm32"))]
        self.notifications.poll();
        record_stage!("notifications", stage_started_at);
        let stage_started_at = Instant::now();
        self.apply_pending_tile_changes(ctx);
        record_stage!("tile_changes", stage_started_at);

        let stage_started_at = Instant::now();
        let memory_trim = crate::take_memory_trim_request();
        if memory_trim > 0 && !self.map_state.try_trim_memory(memory_trim > 1) {
            crate::request_memory_trim(memory_trim > 1);
            ctx.request_repaint_after(Duration::from_millis(16));
        }
        record_stage!("memory_trim", stage_started_at);

        let stage_started_at = Instant::now();
        self.plugins.refresh_development(&mut self.storage);
        record_stage!("plugin_refresh", stage_started_at);

        // Memory diagnostics are intentionally trace-only. Avoid constructing and refreshing
        // a sysinfo process snapshot on normal frames when trace logging is disabled.
        if self.last_memory_log_at.elapsed() >= Duration::from_secs(5) {
            self.last_memory_log_at = Instant::now();
            if log::log_enabled!(log::Level::Trace)
                && let Some(stats) = self.map_state.try_memory_stats()
            {
                log::trace!(
                    "MAP MEMORY rss={} layers={} raster_layers={} tile_states={}/{} tile_images={} decoded_bytes={}/{} active_tile_loads={} displayed_tiles={} tile_gpu_cache_bytes={}/{} gpu_textures={} gpu_live_textures={} gpu_image_bytes={} render_target_bytes={} packed_bundles={} packed_buffer_bytes={}",
                    process_memory_label(),
                    stats.layer_count,
                    stats.raster_layers,
                    stats.tile_states,
                    stats.tile_state_capacity,
                    stats.tile_images,
                    stats.decoded_image_bytes,
                    stats.decoded_image_capacity_bytes,
                    stats.active_tile_loads,
                    stats.displayed_tiles,
                    stats.rendered_tile_cache_bytes,
                    stats.rendered_tile_cache_capacity_bytes,
                    stats.gpu_texture_entries,
                    stats.gpu_live_texture_entries,
                    stats.gpu_image_bytes,
                    stats.gpu_render_target_bytes,
                    stats.gpu_packed_bundles,
                    stats.gpu_packed_buffer_bytes,
                );
            }
        }

        #[cfg(not(target_arch = "wasm32"))]
        let camera_poll_ms = {
            let started = Instant::now();
            camera_polling::poll_and_schedule(ctx, &mut self.camera_feed);
            started.elapsed().as_millis()
        };
        #[cfg(target_arch = "wasm32")]
        let camera_poll_ms = 0;

        if self.last_invite_poll_at.elapsed() >= INVITE_POLL_INTERVAL {
            self.last_invite_poll_at = Instant::now();
            let stage_started_at = Instant::now();
            self.notify_pending_group_invites();
            self.notify_group_events();
            let state = self.runtime.map_state();
            if let Some(state) = state.try_read()
                && let Some(mut chat) = state.chat.try_write()
            {
                for notice in chat.take_tak_room_notices() {
                    self.toasts.add(
                        Toast::info(notice)
                            .with_duration_seconds(6.0)
                            .with_action("Open Groups", ToastAction::OpenGroups),
                    );
                }
            }
            record_stage!("group_notifications", stage_started_at);
        }

        let total_ms = started_at.elapsed().as_millis();
        if total_ms >= 20 {
            log::warn!(
                "Felrax UI maintenance stages total_ms={total_ms} camera_poll_ms={camera_poll_ms} stages={stages:?}"
            );
        }

        camera_poll_ms
    }

    fn notify_pending_group_invites(&mut self) {
        for invite in pending_inbound_invites() {
            if self
                .notified_group_invites
                .insert(invite.request_id.clone())
            {
                let group_name = if invite.group_name.is_empty() {
                    "unnamed group"
                } else {
                    invite.group_name.as_str()
                };
                self.toasts.add(
                    Toast::info(format!("New invite for {group_name}"))
                        .with_duration_seconds(5.0)
                        .with_action("Open Groups", ToastAction::OpenGroups),
                );
            }
        }
    }

    fn notify_group_events(&mut self) {
        let profile_handle = self.profile_store.profile();
        let Some(profile) = profile_handle.try_read() else {
            return;
        };
        let notifications = &profile.group_notifications;
        let unread = notifications.iter().filter(|event| !event.read).count();
        self.menu_state.write().unread_group_notifications = unread;
        let known = notifications
            .iter()
            .map(|event| event.id.clone())
            .collect::<std::collections::BTreeSet<_>>();
        self.notified_group_events
            .retain(|event_id| known.contains(event_id));
        let unread_events = notifications
            .iter()
            .filter(|event| !event.read)
            .map(|event| (event.id.clone(), event.body.clone()))
            .collect::<Vec<_>>();
        drop(profile);
        for (event_id, body) in unread_events {
            if self.notified_group_events.insert(event_id) {
                self.toasts.add(
                    Toast::error(body)
                        .with_duration_seconds(8.0)
                        .with_action("Open Groups", ToastAction::OpenGroups),
                );
            }
        }
    }
}
