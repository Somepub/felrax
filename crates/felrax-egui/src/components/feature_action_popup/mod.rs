use eframe::egui::{Align2, Button, Ui, Window};
use felrax_core::{dispatcher::DispatcherHandle, map::controller::FeatureInput};

use crate::components::UiStateHandle;

pub struct FeatureActionPopup {
    menu_state: UiStateHandle,
    dispatcher: DispatcherHandle,
}

impl FeatureActionPopup {
    pub fn new(menu_state: UiStateHandle, dispatcher: DispatcherHandle) -> Self {
        Self {
            menu_state,
            dispatcher,
        }
    }

    pub fn show(self, ui: &mut Ui, selected_uids: &[String]) {
        {
            let menu = self.menu_state.read();

            if !menu.show_feature_action || menu.show_draw_selection || menu.show_marker_selection {
                return;
            }
        }

        Window::new("Features")
            .collapsible(false)
            .resizable(false)
            .default_width(300.0)
            .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ui.ctx(), |ui| {
                if selected_uids.is_empty() {
                    ui.label("No features");
                    self.menu_state.write().show_feature_action = false;
                    return;
                }

                for uid in selected_uids {
                    ui.horizontal(|ui| {
                        ui.label(uid);
                        ui.separator();

                        if ui.add(Button::new("Delete")).clicked() {
                            self.dispatcher
                                .dispatch_feature(FeatureInput::Remove { uid: uid.clone() });

                            self.menu_state.write().show_feature_action = false;
                        }
                    });
                }

                if ui.button("Close").clicked() {
                    self.menu_state.write().show_feature_action = false;
                }
            });
    }
}
