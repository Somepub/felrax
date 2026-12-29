//! Panel lifecycle management for the Felrax UI.

use super::app::FelraxUi;
use eframe::egui::Ui;

impl FelraxUi {
    pub(crate) fn show_panels(&mut self, ui: &mut Ui) {
        self.feature_tools.show(ui);
        self.show_tile_switch(ui);

        self.plugins
            .show(ui, &mut self.storage, &mut self.toasts, &self.runtime);
        if let Some(limit) = self.settings.show(ui) {
            self.apply_tile_cache_limit(limit);
        }
        self.groups.show(ui, &mut self.toasts, &self.runtime);
        #[cfg(not(target_arch = "wasm32"))]
        self.notifications.show(ui);
        if self.groups.is_chat_open() || self.chat.is_open() {
            self.runtime.context().network.request_chat_history();
        }
        let bulk_deleted = self
            .map_objects
            .show(ui, &self.runtime, &mut self.map_state);
        if !bulk_deleted.is_empty() {
            let dispatcher = self.runtime.dispatcher();
            for uid in bulk_deleted {
                self.delete_map_object(&uid, &dispatcher);
            }
        }
        self.tasks.show(
            ui,
            &self.runtime,
            &self.menu_state,
            &mut self.pending_map_focus,
            false,
        );
        self.object_info.show(ui, &self.runtime);
        self.network_monitor.show(ui);
        #[cfg(not(target_arch = "wasm32"))]
        self.power_profiler.show(ui);
        self.routes.show(ui);
        self.about.show(ui);
        self.codex.show(ui);

        if self.chat.is_open() {
            if let Some(view) = self.map_state.last_rendered_view().cloned() {
                if self.chat.show(ui, &view, &self.runtime) {
                    self.map_state.request_redraw();
                }
            } else {
                ui.ctx().request_repaint();
            }
        }

        #[cfg(not(target_arch = "wasm32"))]
        self.camera_feed.show(ui);
    }
}
