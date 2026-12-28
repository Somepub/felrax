//! Menu toolbar handling for reusable UI widgets.

use crate::ui::components::ButtonSpec;
use crate::ui::components::tokens::SW;
use crate::ui::{
    components::{ButtonContent, ButtonVariant, ComponentButtons, ComponentIcons, UiIcon, UiTheme},
    platform::margin::safe_insets,
    state::{Panel, UiStateHandle},
    widget_margin::MapWidget,
};
use eframe::egui::{
    self, Align2, Area, Color32, CornerRadius, Frame, Id, Margin, Popup, Rect, RectAlign, Sense,
    Stroke, Ui, pos2, vec2,
};
use felrax_core::group::discovery::pending_inbound_invite_count;
use felrax_core::ui_profile;
use felrax_core::{group::display_group_id, map::MapStateHandle, profile::ProfileStoreHandle};

#[derive(Clone, Copy, Debug)]
struct ToolbarItem {
    panel: Panel,
    icon: UiIcon,
    label: &'static str,
}

const TOOLBAR: &[ToolbarItem] = &[
    ToolbarItem {
        panel: Panel::Marker,
        icon: UiIcon::MapPin,
        label: "Add to Map",
    },
    ToolbarItem {
        panel: Panel::MapObjects,
        icon: UiIcon::Stack,
        label: "Map Objects",
    },
    ToolbarItem {
        panel: Panel::Tiles,
        icon: UiIcon::Map,
        label: "Map Tiles",
    },
    ToolbarItem {
        panel: Panel::Servers,
        icon: UiIcon::NetworkWeb,
        label: "Servers",
    },
    ToolbarItem {
        panel: Panel::Groups,
        icon: UiIcon::Users,
        label: "Groups",
    },
    ToolbarItem {
        panel: Panel::Settings,
        icon: UiIcon::Settings,
        label: "Settings",
    },
    ToolbarItem {
        panel: Panel::Codex,
        icon: UiIcon::Guide,
        label: "Guide",
    },
];

const MORE_MENU: &[ToolbarItem] = &[
    ToolbarItem {
        panel: Panel::Tasks,
        icon: UiIcon::Check,
        label: "Tasks",
    },
    #[cfg(not(target_arch = "wasm32"))]
    ToolbarItem {
        panel: Panel::Camera,
        icon: UiIcon::Camera,
        label: "Camera Feed",
    },
    #[cfg(not(target_arch = "wasm32"))]
    ToolbarItem {
        panel: Panel::Notifications,
        icon: UiIcon::Bell,
        label: "Notifications",
    },
    #[cfg(not(target_arch = "wasm32"))]
    ToolbarItem {
        panel: Panel::Plugins,
        icon: UiIcon::Puzzle,
        label: "Plugins",
    },
    ToolbarItem {
        panel: Panel::NetworkMonitor,
        icon: UiIcon::Pulse,
        label: "Network monitor",
    },
    #[cfg(not(target_arch = "wasm32"))]
    ToolbarItem {
        panel: Panel::Routes,
        icon: UiIcon::Navigation,
        label: "Track History",
    },
    #[cfg(not(target_arch = "wasm32"))]
    ToolbarItem {
        panel: Panel::PowerProfiler,
        icon: UiIcon::Power,
        label: "Power profiler",
    },
    ToolbarItem {
        panel: Panel::About,
        icon: UiIcon::Info,
        label: "About Felrax",
    },
];

pub struct MenuToolbar {
    ui_state: UiStateHandle,
    map_state: MapStateHandle,
    profile_store: ProfileStoreHandle,
    #[cfg(not(target_arch = "wasm32"))]
    active_streams: usize,
}

#[derive(Clone, Copy)]
struct ToolbarMetrics {
    button: f32,
    icon: f32,
    gap: f32,
    padding: i8,
    radius: u8,
    button_radius: u8,
    badge_radius: f32,
}

#[derive(Clone, Copy, Default)]
struct ToolbarStateSnapshot {
    active_panel: Option<Panel>,
    unread_group_notifications: usize,
    unread_notifications: usize,
    pending_group_invites: usize,
    unread_group_messages: usize,
}

impl ToolbarMetrics {
    fn current() -> Self {
        let compact = ui_profile::compact_ui();
        Self {
            button: if compact { 32.0 } else { 44.0 },
            icon: 20.0,
            gap: 4.0,
            padding: 6,
            radius: 12,
            button_radius: 8,
            badge_radius: 5.0,
        }
    }

    fn size(self) -> eframe::egui::Vec2 {
        let item_count = (TOOLBAR.len() + 1) as f32;
        let gaps = TOOLBAR.len() as f32;
        let padding = f32::from(self.padding) * 2.0;
        vec2(
            self.button * item_count + self.gap * gaps + padding,
            self.button + padding,
        )
    }
}

impl MenuToolbar {
    pub fn new(
        ui_state: UiStateHandle,
        map_state: MapStateHandle,
        profile_store: ProfileStoreHandle,
        #[cfg(not(target_arch = "wasm32"))] active_streams: usize,
    ) -> Self {
        Self {
            ui_state,
            map_state,
            profile_store,
            #[cfg(not(target_arch = "wasm32"))]
            active_streams,
        }
    }

    pub fn show(&self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let snapshot_id = Id::unique("menu_toolbar_state_snapshot");
        let mut toolbar_state = ctx
            .data(|data| data.get_temp::<ToolbarStateSnapshot>(snapshot_id))
            .unwrap_or_default();
        if let Some(state) = self.ui_state.try_read() {
            toolbar_state = ToolbarStateSnapshot {
                active_panel: state.active_panel(),
                unread_group_notifications: state.unread_group_notifications,
                unread_notifications: state.unread_notifications,
                ..toolbar_state
            };
        } else {
            ctx.request_repaint();
        }
        if let Some(count) = pending_inbound_invite_count() {
            toolbar_state.pending_group_invites = count;
        } else {
            ctx.request_repaint();
        }
        if let Some(count) = self.unread_group_message_count() {
            toolbar_state.unread_group_messages = count;
        } else {
            ctx.request_repaint();
        }
        ctx.data_mut(|data| data.insert_temp(snapshot_id, toolbar_state));
        let active_panel = toolbar_state.active_panel;
        let pending_group_invites = toolbar_state.pending_group_invites;
        let unread_group_notifications = toolbar_state.unread_group_notifications;
        let unread_notifications = toolbar_state.unread_notifications;
        let unread_group_messages = toolbar_state.unread_group_messages;

        let theme = UiTheme::tactical_dark();
        let metrics = ToolbarMetrics::current();
        let margins = MapWidget::MenuToolbar.margins(&ctx);
        let (safe_top, _, safe_left, _) = safe_insets(ctx.pixels_per_point());

        let mut clicked_panel = None;

        Area::new(Id::unique("menu_toolbar"))
            .order(egui::Order::Foreground)
            .anchor(
                Align2::LEFT_TOP,
                [safe_left + margins.left, safe_top + margins.top],
            )
            .show(&ctx, |ui| {
                ui.spacing_mut().item_spacing.x = 0.0;

                Frame::new()
                    .fill(theme.toolbar_bg)
                    .stroke(Stroke::new(SW, theme.toolbar_border))
                    .corner_radius(CornerRadius::same(metrics.radius))
                    .inner_margin(Margin::same(metrics.padding))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            for (index, item) in TOOLBAR.iter().enumerate() {
                                let active = active_panel == Some(item.panel);
                                let badge_count = if item.panel == Panel::Groups {
                                    pending_group_invites
                                        .saturating_add(unread_group_messages)
                                        .saturating_add(unread_group_notifications)
                                } else {
                                    #[cfg(not(target_arch = "wasm32"))]
                                    {
                                        if item.panel == Panel::Camera {
                                            self.active_streams
                                        } else {
                                            0
                                        }
                                    }
                                    #[cfg(target_arch = "wasm32")]
                                    {
                                        0
                                    }
                                };

                                let (rect, response) = ui.allocate_exact_size(
                                    vec2(metrics.button, metrics.button),
                                    Sense::click(),
                                );

                                let fill = if active {
                                    theme.toolbar_active_bg
                                } else if response.hovered() {
                                    theme.toolbar_hover_bg
                                } else {
                                    Color32::TRANSPARENT
                                };

                                ui.painter().rect_filled(
                                    rect,
                                    CornerRadius::same(metrics.button_radius),
                                    fill,
                                );

                                let icon_color = if active {
                                    theme.primary
                                } else {
                                    theme.text_muted
                                };

                                ComponentIcons::paint(
                                    ui,
                                    rect.center(),
                                    item.icon,
                                    icon_color,
                                    metrics.icon,
                                );

                                if badge_count > 0 {
                                    let badge_center = rect.right_top() + vec2(-8.0, 8.0);
                                    ui.painter().circle_filled(
                                        badge_center,
                                        metrics.badge_radius,
                                        theme.toolbar_badge,
                                    );

                                    if badge_count < 10 {
                                        ui.painter().text(
                                            badge_center,
                                            Align2::CENTER_CENTER,
                                            badge_count.to_string(),
                                            eframe::egui::FontId::proportional(8.0),
                                            theme.text,
                                        );
                                    }
                                }

                                if response.clicked() {
                                    clicked_panel = Some(item.panel);
                                }

                                response.on_hover_text(item.label);

                                if index + 1 < TOOLBAR.len() {
                                    ui.add_space(metrics.gap);
                                }
                            }

                            ui.add_space(metrics.gap);
                            let more_rect =
                                ui.allocate_space(vec2(metrics.button, metrics.button)).1;
                            let more_active = MORE_MENU
                                .iter()
                                .any(|item| active_panel == Some(item.panel));
                            let more_response = ComponentButtons::button_response(
                                ui,
                                ButtonSpec {
                                    rect: more_rect,
                                    theme,
                                    label: "",
                                    id: Id::unique("menu_toolbar_more"),
                                    variant: if more_active {
                                        ButtonVariant::Selected
                                    } else {
                                        ButtonVariant::Ghost
                                    },
                                    content: ButtonContent::IconOnly(UiIcon::DotsThree),
                                    enabled: true,
                                },
                            )
                            .on_hover_text("More");

                            let more_badge_count = unread_notifications.saturating_add({
                                #[cfg(not(target_arch = "wasm32"))]
                                {
                                    self.active_streams
                                }
                                #[cfg(target_arch = "wasm32")]
                                {
                                    0
                                }
                            });
                            if more_badge_count > 0 {
                                let badge_center = more_rect.right_top() + vec2(-8.0, 8.0);
                                ui.painter().circle_filled(
                                    badge_center,
                                    metrics.badge_radius,
                                    theme.toolbar_badge,
                                );
                                if more_badge_count < 10 {
                                    ui.painter().text(
                                        badge_center,
                                        Align2::CENTER_CENTER,
                                        more_badge_count.to_string(),
                                        eframe::egui::FontId::proportional(8.0),
                                        theme.text,
                                    );
                                }
                            }

                            let popup_id = Id::unique("menu_toolbar_more_popup");
                            Popup::menu(&more_response)
                                .id(popup_id)
                                .align(RectAlign::BOTTOM_END)
                                .width(220.0)
                                .frame(
                                    Frame::new()
                                        .fill(theme.card)
                                        .stroke(Stroke::new(SW, theme.border))
                                        .corner_radius(CornerRadius::same(metrics.radius))
                                        .inner_margin(Margin::same(6)),
                                )
                                .show(|ui| {
                                    ui.spacing_mut().item_spacing.y = 4.0;
                                    for item in MORE_MENU {
                                        let (_, rect) =
                                            ui.allocate_space(vec2(ui.available_width(), 38.0));
                                        let active = active_panel == Some(item.panel);
                                        let label = if item.panel == Panel::Notifications
                                            && unread_notifications > 0
                                        {
                                            format!("{} ({unread_notifications})", item.label)
                                        } else {
                                            item.label.to_owned()
                                        };
                                        if ComponentButtons::button(
                                            ui,
                                            ButtonSpec {
                                                rect,
                                                theme,
                                                label: &label,
                                                id: popup_id.with(item.label),
                                                variant: if active {
                                                    ButtonVariant::Selected
                                                } else {
                                                    ButtonVariant::Ghost
                                                },
                                                content: ButtonContent::IconLeading(item.icon),
                                                enabled: true,
                                            },
                                        ) {
                                            clicked_panel = Some(item.panel);
                                            Popup::close_id(ui.ctx(), popup_id);
                                        }

                                        #[cfg(not(target_arch = "wasm32"))]
                                        if item.panel == Panel::Camera && self.active_streams > 0 {
                                            let badge_center = rect.right_top() + vec2(-14.0, 10.0);
                                            ui.painter().circle_filled(
                                                badge_center,
                                                metrics.badge_radius,
                                                theme.toolbar_badge,
                                            );
                                            if self.active_streams < 10 {
                                                ui.painter().text(
                                                    badge_center,
                                                    Align2::CENTER_CENTER,
                                                    self.active_streams.to_string(),
                                                    eframe::egui::FontId::proportional(8.0),
                                                    theme.text,
                                                );
                                            }
                                        }
                                    }
                                });
                        });
                    });
            });

        if let Some(panel) = clicked_panel {
            self.ui_state.write().toggle_panel(panel);
        }
    }

    fn unread_group_message_count(&self) -> Option<usize> {
        let profile = self.profile_store.profile();
        let profile = profile.try_read()?;
        let state = self.map_state.try_read()?;
        let chat = state.chat.try_read()?;
        Some(
            profile
                .groups
                .entries
                .values()
                .fold(0usize, |total, group| {
                    total.saturating_add(
                        chat.unread
                            .get(&display_group_id(group.id))
                            .copied()
                            .unwrap_or_default(),
                    )
                }),
        )
    }

    pub fn map_rect(ctx: &egui::Context) -> Rect {
        let metrics = ToolbarMetrics::current();
        let margins = MapWidget::MenuToolbar.margins(ctx);
        let (safe_top, _, safe_left, _) = safe_insets(ctx.pixels_per_point());
        let min = pos2(safe_left + margins.left, safe_top + margins.top);
        Rect::from_min_size(min, metrics.size())
    }
}
