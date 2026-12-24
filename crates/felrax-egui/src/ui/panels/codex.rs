//! In-app guide navigation and first-launch prompt.

mod article_widgets;
mod groups;
mod markers;

#[cfg(target_arch = "wasm32")]
mod browser;
#[cfg(not(target_arch = "wasm32"))]
mod felrax_server;
#[cfg(not(target_arch = "wasm32"))]
mod location;
#[cfg(not(target_arch = "wasm32"))]
mod offline_maps;
#[cfg(not(target_arch = "wasm32"))]
mod overview;
#[cfg(not(target_arch = "wasm32"))]
mod plugins;
#[cfg(not(target_arch = "wasm32"))]
mod settings;
#[cfg(not(target_arch = "wasm32"))]
mod tak_server;
#[cfg(not(target_arch = "wasm32"))]
mod track_history;
#[cfg(not(target_arch = "wasm32"))]
mod troubleshooting;
#[cfg(not(target_arch = "wasm32"))]
mod video;

use crate::ui::{
    components::{
        ActionButtonSpec, ButtonContent, ButtonSize, ButtonSpec, ButtonVariant, ComponentButtons,
        ComponentIcons, UiIcon, UiTheme,
        tokens::{
            BUTTON_H_LARGE, F9, FHEADER, FL, FM, FS, FXL, R10, R14, S4, S6, S8, S10, S12, S14, S16,
            SW,
        },
    },
    platform::margin::safe_rect,
    state::{Panel, UiStateHandle},
};
use article_widgets::{bullet, callout, codex_link, flow_diagram, heading, step};
use eframe::egui::{
    Align, Align2, Area, Frame, Id, Label, Layout, Margin, Order, Rect, RichText, ScrollArea,
    Sense, Stroke, StrokeKind, Ui, UiBuilder, pos2, vec2,
};
use felrax_core::{profile::ProfileStoreHandle, ui_profile};

#[cfg(not(target_arch = "wasm32"))]
use article_widgets::external_codex_link;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum CodexTopic {
    Overview,
    FelraxServer,
    #[cfg(not(target_arch = "wasm32"))]
    TakServer,
    Groups,
    Location,
    Markers,
    OfflineMaps,
    #[cfg(not(target_arch = "wasm32"))]
    TrackHistory,
    #[cfg(not(target_arch = "wasm32"))]
    Plugins,
    Settings,
    #[cfg(not(target_arch = "wasm32"))]
    Video,
    Troubleshooting,
}

impl CodexTopic {
    const ALL: &'static [Self] = &[
        Self::Overview,
        Self::FelraxServer,
        #[cfg(not(target_arch = "wasm32"))]
        Self::TakServer,
        #[cfg(not(target_arch = "wasm32"))]
        Self::Plugins,
        Self::Groups,
        Self::Location,
        Self::Markers,
        Self::OfflineMaps,
        #[cfg(not(target_arch = "wasm32"))]
        Self::TrackHistory,
        Self::Settings,
        #[cfg(not(target_arch = "wasm32"))]
        Self::Video,
        Self::Troubleshooting,
    ];

    fn title(self) -> &'static str {
        match self {
            Self::Overview => "Team setup",
            Self::FelraxServer => "Felrax server",
            #[cfg(not(target_arch = "wasm32"))]
            Self::TakServer => "TAK server",
            Self::Groups => "Groups",
            Self::Location => "Location and PLI",
            Self::Markers => "Markers, drawings and images",
            Self::OfflineMaps => "Maps and tiles",
            #[cfg(not(target_arch = "wasm32"))]
            Self::TrackHistory => "Track history",
            #[cfg(not(target_arch = "wasm32"))]
            Self::Plugins => "Plugins",
            Self::Settings => "Settings and diagnostics",
            #[cfg(not(target_arch = "wasm32"))]
            Self::Video => "Video stream",
            Self::Troubleshooting => "Troubleshooting",
        }
    }

    fn summary(self) -> &'static str {
        match self {
            Self::Overview => "Connect to your team, share your location, and send map items.",
            Self::FelraxServer => {
                if cfg!(target_arch = "wasm32") {
                    "Check the browser connection to the public Felrax server."
                } else {
                    "Use the public server or one your team provides."
                }
            }
            #[cfg(not(target_arch = "wasm32"))]
            Self::TakServer => "Import your certificate, connect, and select TAK channels.",
            Self::Groups => "Create a group and choose who receives updates.",
            Self::Location => "Choose a position source and set the update interval.",
            Self::Markers => {
                "Add points, photos, or drawings to the map and choose who receives them."
            }
            Self::OfflineMaps => "Import ATAK maps, connect tile servers, or open offline maps.",
            #[cfg(not(target_arch = "wasm32"))]
            Self::TrackHistory => "Review server history of reported positions.",
            #[cfg(not(target_arch = "wasm32"))]
            Self::Plugins => "Enable an add-on, check whether it is connected, or remove it.",
            Self::Settings => "Change profile, map, storage, and network options.",
            #[cfg(not(target_arch = "wasm32"))]
            Self::Video => "Start or watch a camera stream.",
            Self::Troubleshooting => {
                "Fix blank maps, missing positions, connection issues, or clipboard problems."
            }
        }
    }

    fn icon(self) -> UiIcon {
        match self {
            Self::Overview => UiIcon::Guide,
            Self::FelraxServer => UiIcon::NetworkWeb,
            #[cfg(not(target_arch = "wasm32"))]
            Self::TakServer => UiIcon::NetworkWeb,
            Self::Groups => UiIcon::Users,
            Self::Location => UiIcon::Crosshair,
            Self::Markers => UiIcon::MapPin,
            Self::OfflineMaps => UiIcon::Local,
            #[cfg(not(target_arch = "wasm32"))]
            Self::TrackHistory => UiIcon::Navigation,
            #[cfg(not(target_arch = "wasm32"))]
            Self::Plugins => UiIcon::Puzzle,
            Self::Settings => UiIcon::Settings,
            #[cfg(not(target_arch = "wasm32"))]
            Self::Video => UiIcon::Camera,
            Self::Troubleshooting => UiIcon::Info,
        }
    }
}

pub struct CodexPanel {
    menu_state: UiStateHandle,
    selected: CodexTopic,
    mobile_article_open: bool,
}

impl CodexPanel {
    pub fn new(menu_state: UiStateHandle) -> Self {
        Self {
            menu_state,
            selected: CodexTopic::Overview,
            mobile_article_open: false,
        }
    }

    pub fn show(&mut self, ui: &mut Ui) {
        if !self.menu_state.read().is_open(Panel::Codex) {
            return;
        }

        let ctx = ui.ctx().clone();
        let screen = safe_rect(ctx.content_rect(), ctx.pixels_per_point());
        let theme = UiTheme::tactical_dark();
        let menu_state = self.menu_state.clone();

        if ctx.input(|input| input.key_pressed(eframe::egui::Key::Escape)) {
            menu_state.write().close_panel(Panel::Codex);
            return;
        }

        Area::new(Id::unique("codex_panel_document"))
            .order(Order::Tooltip)
            .constrain_to(screen)
            .constrain(false)
            .default_size(screen.size())
            .fixed_pos(screen.min)
            .show(&ctx, |ui| {
                ui.set_min_size(screen.size());
                ui.set_max_size(screen.size());
                let (surface, _) = ui.allocate_exact_size(screen.size(), Sense::hover());
                ui.painter().rect_filled(surface, 0.0, theme.bg);
                ui.painter().rect_stroke(
                    surface,
                    0.0,
                    Stroke::new(SW, theme.border),
                    StrokeKind::Inside,
                );

                let content = surface.shrink2(vec2(
                    if ui_profile::compact_ui() { 12.0 } else { 24.0 },
                    if ui_profile::compact_ui() { 10.0 } else { 18.0 },
                ));
                ui.scope_builder(UiBuilder::new().max_rect(content), |ui| {
                    self.show_header(ui, theme, &menu_state);
                    ui.separator();
                    self.show_body(ui, theme);
                });
            });
    }

    fn show_header(&self, ui: &mut Ui, theme: UiTheme, menu_state: &UiStateHandle) {
        ui.allocate_ui_with_layout(
            vec2(ui.available_width(), 68.0),
            Layout::left_to_right(Align::Center),
            |ui| {
                let (icon_rect, _) = ui.allocate_exact_size(vec2(38.0, 38.0), Sense::hover());
                ui.painter().rect_filled(icon_rect, R10, theme.primary_soft);
                ComponentIcons::paint(ui, icon_rect.center(), UiIcon::Guide, theme.primary, 20.0);
                ui.add_space(S12);
                ui.vertical(|ui| {
                    ui.label(RichText::new("Guide").size(FXL).strong().color(theme.text));
                    ui.label(
                        RichText::new(format!(
                            "Setup, sharing, maps, and troubleshooting · {}",
                            codex_platform_label()
                        ))
                        .size(FS)
                        .color(theme.text_muted),
                    );
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let (close_rect, _) = ui.allocate_exact_size(vec2(38.0, 38.0), Sense::hover());
                    if ComponentButtons::icon_button(
                        ui,
                        close_rect,
                        theme,
                        UiIcon::Close,
                        Id::unique("codex_close"),
                    ) {
                        menu_state.write().close_panel(Panel::Codex);
                    }
                    ui.add_space(S12);
                });
            },
        );
    }

    fn show_body(&mut self, ui: &mut Ui, theme: UiTheme) {
        let body = ui.available_rect_before_wrap();
        if body.width() < 620.0 {
            if self.mobile_article_open {
                ui.horizontal(|ui| {
                    if ComponentButtons::action_button(
                        ui,
                        ActionButtonSpec {
                            theme,
                            label: "All topics",
                            id: Id::unique("codex_mobile_back"),
                            variant: ButtonVariant::Ghost,
                            content: ButtonContent::IconLeading(UiIcon::ArrowLeft),
                            size: ButtonSize::Compact,
                            enabled: true,
                        },
                    ) {
                        self.mobile_article_open = false;
                    }
                });
                ui.add_space(S6);
                ScrollArea::vertical()
                    .id_salt(("codex_article_scroll", self.selected))
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        self.show_article(ui, theme);
                    });
            } else {
                self.show_mobile_topics(ui, theme);
            }
            return;
        }
        let compact = ui_profile::compact_ui();
        let nav_width = if compact { 190.0 } else { 246.0 };
        let gutter = if compact { 14.0 } else { 24.0 };
        let article =
            Rect::from_min_max(pos2(body.left() + nav_width + gutter, body.top()), body.max);
        let navigation = Rect::from_min_size(body.min, vec2(nav_width, body.height()));

        ui.scope_builder(UiBuilder::new().max_rect(navigation), |ui| {
            self.show_navigation(ui, theme, nav_width);
        });
        ui.painter().line_segment(
            [
                pos2(article.left() - gutter * 0.5, body.top()),
                pos2(article.left() - gutter * 0.5, body.bottom()),
            ],
            Stroke::new(SW, theme.border_soft),
        );
        ui.scope_builder(UiBuilder::new().max_rect(article), |ui| {
            let padding = if compact { 8.0 } else { 18.0 };
            let max_content_width = if compact { article.width() } else { 980.0 };
            let content_width = (max_content_width.min(article.width()) - padding * 2.0).max(1.0);
            let article_rect = Rect::from_min_size(
                pos2(article.left() + padding, article.top()),
                vec2(content_width, article.height()),
            );
            ui.scope_builder(UiBuilder::new().max_rect(article_rect), |ui| {
                ScrollArea::vertical()
                    .id_salt(("codex_article_scroll", self.selected))
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.set_width(article_rect.width().max(1.0));
                        self.show_article(ui, theme);
                    });
            });
        });
    }

    fn show_mobile_topics(&mut self, ui: &mut Ui, theme: UiTheme) {
        ui.label(
            RichText::new("Browse topics")
                .size(FHEADER)
                .strong()
                .color(theme.text),
        );
        ui.add_space(S8);
        ScrollArea::vertical()
            .id_salt("codex_mobile_topics")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                for &topic in CodexTopic::ALL {
                    let (rect, _) =
                        ui.allocate_exact_size(vec2(ui.available_width(), 62.0), Sense::hover());
                    if ComponentButtons::button(
                        ui,
                        ButtonSpec {
                            rect,
                            theme,
                            label: topic.title(),
                            id: Id::unique(("codex_mobile_topic", topic)),
                            variant: ButtonVariant::Secondary,
                            content: ButtonContent::IconLeading(topic.icon()),
                            enabled: true,
                        },
                    ) {
                        self.selected = topic;
                        self.mobile_article_open = true;
                    }
                    ui.add_space(S6);
                    ui.label(
                        RichText::new(topic.summary())
                            .size(FS)
                            .color(theme.text_muted),
                    );
                    ui.add_space(S8);
                }
            });
    }

    fn show_navigation(&mut self, ui: &mut Ui, theme: UiTheme, width: f32) {
        let outer = ui.max_rect();
        let (rail, _) = ui.allocate_exact_size(outer.size(), Sense::hover());
        ui.painter().rect_filled(rail, R10, theme.rail);
        ui.painter().rect_stroke(
            rail,
            R10,
            Stroke::new(SW, theme.border_soft),
            StrokeKind::Inside,
        );

        let inner = rail.shrink(8.0);
        ui.scope_builder(UiBuilder::new().max_rect(inner), |ui| {
            ui.set_min_width(width - 16.0);
            ui.set_max_width(width - 16.0);
            ui.label(
                RichText::new("CONTENTS")
                    .size(F9)
                    .strong()
                    .color(theme.section),
            );
            ui.add_space(S6);
            ScrollArea::vertical()
                .id_salt("codex_navigation_scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.set_width(inner.width());
                    for &topic in CodexTopic::ALL {
                        let active = self.selected == topic;
                        let (rect, _) = ui.allocate_exact_size(
                            vec2(
                                inner.width(),
                                if ui_profile::compact_ui() { 34.0 } else { 38.0 },
                            ),
                            Sense::hover(),
                        );
                        if ComponentButtons::button(
                            ui,
                            ButtonSpec {
                                rect,
                                theme,
                                label: topic.title(),
                                id: Id::unique(("codex_topic", topic)),
                                variant: if active {
                                    ButtonVariant::Selected
                                } else {
                                    ButtonVariant::Ghost
                                },
                                content: ButtonContent::IconLeading(topic.icon()),
                                enabled: true,
                            },
                        ) {
                            self.selected = topic;
                        }
                        ui.add_space(2.0);
                    }
                });
        });
    }

    fn show_article(&mut self, ui: &mut Ui, theme: UiTheme) {
        let topic = self.selected;
        ui.label(
            RichText::new(topic.title())
                .size(FL + 3.0)
                .strong()
                .color(theme.text),
        );
        ui.add_space(S4);
        ui.label(
            RichText::new(topic.summary())
                .size(FM)
                .color(theme.text_muted),
        );
        ui.add_space(S14);

        match topic {
            CodexTopic::Overview => self.show_overview(ui, theme),
            CodexTopic::FelraxServer => self.show_felrax_server(ui, theme),
            #[cfg(not(target_arch = "wasm32"))]
            CodexTopic::TakServer => self.show_tak_server(ui, theme),
            CodexTopic::Groups => self.show_groups(ui, theme),
            CodexTopic::Location => self.show_location(ui, theme),
            CodexTopic::Markers => self.show_markers(ui, theme),
            CodexTopic::OfflineMaps => self.show_offline_maps(ui, theme),
            #[cfg(not(target_arch = "wasm32"))]
            CodexTopic::TrackHistory => self.show_track_history(ui, theme),
            #[cfg(not(target_arch = "wasm32"))]
            CodexTopic::Plugins => self.show_plugins(ui, theme),
            CodexTopic::Settings => self.show_settings(ui, theme),
            #[cfg(not(target_arch = "wasm32"))]
            CodexTopic::Video => self.show_video(ui, theme),
            CodexTopic::Troubleshooting => self.show_troubleshooting(ui, theme),
        }
    }
}

pub(crate) fn show_first_launch_prompt(
    ctx: &eframe::egui::Context,
    profile_store: &ProfileStoreHandle,
    menu_state: &UiStateHandle,
) -> bool {
    let theme = UiTheme::tactical_dark();
    let screen = ctx.content_rect();
    let mut decision = false;

    Area::new(Id::unique("codex_first_launch_backdrop"))
        .order(Order::Foreground)
        .fixed_pos(screen.min)
        .show(ctx, |ui| {
            let (rect, _) = ui.allocate_exact_size(screen.size(), Sense::click());
            ui.painter().rect_filled(rect, 0.0, theme.modal_scrim);
        });

    Area::new(Id::unique("codex_first_launch_dialog"))
        .order(Order::Tooltip)
        .anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0))
        .show(ctx, |ui| {
            ui.set_width((screen.width() - 32.0).min(500.0));
            Frame::new()
                .fill(theme.card)
                .stroke(Stroke::new(SW, theme.border))
                .corner_radius(R14)
                .inner_margin(Margin::same(20))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let (rect, _) = ui.allocate_exact_size(vec2(44.0, 44.0), Sense::hover());
                        ui.painter().circle_filled(rect.center(), 22.0, theme.primary_soft);
                        ComponentIcons::paint(ui, rect.center(), UiIcon::Guide, theme.primary, 24.0);
                        ui.add_space(S10);
                        ui.vertical(|ui| {
                            ui.label(RichText::new("New to Felrax?").size(FXL).strong().color(theme.text));
                            ui.label(RichText::new("Open the Guide").size(FM).color(theme.text_muted));
                        });
                    });
                    ui.add_space(S14);
                    ui.add(Label::new(RichText::new(if cfg!(target_arch = "wasm32") {
                        "Learn how to use the public server, create groups, share your position, place map objects, and manage browser settings."
                    } else {
                        "Learn how to connect servers, create groups, share your position, place map objects, use settings, stream video, and manage plugins."
                    }).size(FM).color(theme.text)).wrap());
                    ui.add_space(S16);
                    let width = ui.available_width();
                    let gap = S8;
                    let button_width = ((width - gap) * 0.5).max(1.0);
                    let (row, _) = ui.allocate_exact_size(vec2(width, BUTTON_H_LARGE), Sense::hover());
                    let later = Rect::from_min_size(row.min, vec2(button_width, BUTTON_H_LARGE));
                    let start = Rect::from_min_size(pos2(later.right() + gap, row.top()), vec2(button_width, BUTTON_H_LARGE));
                    if ComponentButtons::button(ui, ButtonSpec { rect: later, theme, label: "Not now", id: Id::unique("codex_first_launch_later"), variant: ButtonVariant::Secondary, content: ButtonContent::Text, enabled: true }) {
                        profile_store.edit(|profile| profile.settings.guide_tour_seen = true);
                        decision = true;
                    }
                    if ComponentButtons::button(ui, ButtonSpec { rect: start, theme, label: "Open Guide", id: Id::unique("codex_first_launch_start"), variant: ButtonVariant::Primary, content: ButtonContent::IconLeading(UiIcon::Guide), enabled: true }) {
                        profile_store.edit(|profile| profile.settings.guide_tour_seen = true);
                        menu_state.write().open_panel(Panel::Codex);
                        decision = true;
                    }
                });
        });

    decision
}

fn codex_platform_label() -> &'static str {
    #[cfg(target_os = "android")]
    {
        "Android"
    }
    #[cfg(target_arch = "wasm32")]
    {
        "Web"
    }
    #[cfg(all(
        not(target_os = "android"),
        not(target_arch = "wasm32"),
        target_os = "windows"
    ))]
    {
        "Windows"
    }
    #[cfg(all(
        not(target_os = "android"),
        not(target_arch = "wasm32"),
        target_os = "linux"
    ))]
    {
        "Linux"
    }
    #[cfg(all(
        not(target_os = "android"),
        not(target_arch = "wasm32"),
        not(any(target_os = "windows", target_os = "linux"))
    ))]
    {
        "Desktop"
    }
}
