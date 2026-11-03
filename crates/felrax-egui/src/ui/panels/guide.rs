use crate::ui::components::tokens::*;
use crate::ui::{
    components::{ButtonContent, ButtonVariant, ComponentButtons, ComponentIcons, UiIcon, UiTheme},
    state::{Panel, UiStateHandle},
};
use eframe::egui::{
    Align, Align2, Area, FontId, Frame, Id, Layout, Margin, Order, Rect, RichText, ScrollArea,
    Sense, Stroke, StrokeKind, Ui, UiBuilder, pos2, vec2,
};
use felrax_core::profile::ProfileStoreHandle;
use felrax_core::ui_profile;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum GuideTopic {
    Overview,
    FelraxServer,
    TakServer,
    Groups,
    Location,
    Markers,
    Settings,
    Video,
}

impl GuideTopic {
    const ALL: [Self; 8] = [
        Self::Overview,
        Self::FelraxServer,
        Self::TakServer,
        Self::Groups,
        Self::Location,
        Self::Markers,
        Self::Settings,
        Self::Video,
    ];

    fn title(self) -> &'static str {
        match self {
            Self::Overview => "Start here",
            Self::FelraxServer => "Felrax server",
            Self::TakServer => "ATAK server",
            Self::Groups => "Groups",
            Self::Location => "Location and PLI",
            Self::Markers => "Markers and images",
            Self::Settings => "Settings",
            Self::Video => "Video stream",
        }
    }

    fn kicker(self) -> &'static str {
        match self {
            Self::Overview => "START HERE",
            Self::FelraxServer => "SERVER",
            Self::TakServer => "ATAK SERVER",
            Self::Groups => "GROUPS",
            Self::Location => "LOCATION",
            Self::Markers => "MAP OBJECTS",
            Self::Settings => "SETTINGS",
            Self::Video => "VIDEO",
        }
    }

    fn summary(self) -> &'static str {
        match self {
            Self::Overview => "Set up Felrax and send your first update.",
            Self::FelraxServer => "Add a Felrax server or connect to your own.",
            Self::TakServer => "Add a TAK or ATAK server and check TLS.",
            Self::Groups => "Create a group and choose who receives updates.",
            Self::Location => "Choose a position source and set the update interval.",
            Self::Markers => "Place map objects and share them with a group.",
            Self::Settings => "A short explanation of the main settings.",
            Self::Video => "Start or watch a camera stream.",
        }
    }

    fn icon(self) -> UiIcon {
        match self {
            Self::Overview => UiIcon::Guide,
            Self::FelraxServer | Self::TakServer => UiIcon::NetworkWeb,
            Self::Groups => UiIcon::Users,
            Self::Location => UiIcon::Crosshair,
            Self::Markers => UiIcon::MapPin,
            Self::Settings => UiIcon::Settings,
            Self::Video => UiIcon::Camera,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum GuidePlatform {
    Desktop,
    Android,
}

impl GuidePlatform {
    fn label(self) -> &'static str {
        match self {
            Self::Desktop => "Desktop",
            Self::Android => "Android",
        }
    }
}

#[cfg(target_os = "android")]
const GUIDE_PLATFORM: GuidePlatform = GuidePlatform::Android;

#[cfg(not(target_os = "android"))]
const GUIDE_PLATFORM: GuidePlatform = GuidePlatform::Desktop;

pub struct GuidePanel {
    menu_state: UiStateHandle,
    selected: GuideTopic,
}

impl GuidePanel {
    pub fn new(menu_state: UiStateHandle) -> Self {
        Self {
            menu_state,
            selected: GuideTopic::Overview,
        }
    }

    pub fn show(&mut self, ui: &mut Ui) {
        if !self.menu_state.read().is_open(Panel::Guide) {
            return;
        }

        let ctx = ui.ctx().clone();
        let screen = ctx.content_rect();
        let theme = UiTheme::tactical_dark();
        let menu_state = self.menu_state.clone();

        if ctx.input(|input| input.key_pressed(eframe::egui::Key::Escape)) {
            menu_state.write().close_panel(Panel::Guide);
            return;
        }

        Area::new(Id::new("guide_panel_document"))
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
                    ui.label(
                        RichText::new("Field guide")
                            .size(FXL)
                            .strong()
                            .color(theme.text),
                    );
                    ui.label(
                        RichText::new(format!(
                            "Offline handbook - {} edition - 8 topics",
                            GUIDE_PLATFORM.label()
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
                        Id::new("guide_close"),
                    ) {
                        menu_state.write().close_panel(Panel::Guide);
                    }
                    ui.add_space(S12);
                    ui.label(
                        RichText::new(match GUIDE_PLATFORM {
                            GuidePlatform::Desktop => "DESKTOP GUIDE",
                            GuidePlatform::Android => "ANDROID GUIDE",
                        })
                        .size(F9)
                        .strong()
                        .color(theme.primary),
                    );
                });
            },
        );
    }

    fn show_body(&mut self, ui: &mut Ui, theme: UiTheme) {
        let body = ui.available_rect_before_wrap();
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
                    .id_salt("guide_article_scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.set_width(article_rect.width().max(1.0));
                        self.show_article(ui, theme);
                    });
            });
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
            for topic in GuideTopic::ALL {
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
                    rect,
                    theme,
                    topic.title(),
                    Id::new(("guide_topic", topic)),
                    if active {
                        ButtonVariant::Selected
                    } else {
                        ButtonVariant::Ghost
                    },
                    ButtonContent::IconLeading(topic.icon()),
                    true,
                ) {
                    self.selected = topic;
                }
                ui.add_space(2.0);
            }
        });
    }

    fn show_article(&mut self, ui: &mut Ui, theme: UiTheme) {
        let topic = self.selected;
        ui.label(
            RichText::new(topic.kicker())
                .size(F9)
                .strong()
                .color(theme.primary),
        );
        ui.add_space(S4);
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
            GuideTopic::Overview => self.show_overview(ui, theme),
            GuideTopic::FelraxServer => self.show_felrax_server(ui, theme),
            GuideTopic::TakServer => self.show_tak_server(ui, theme),
            GuideTopic::Groups => self.show_groups(ui, theme),
            GuideTopic::Location => self.show_location(ui, theme),
            GuideTopic::Markers => self.show_markers(ui, theme),
            GuideTopic::Settings => self.show_settings(ui, theme),
            GuideTopic::Video => self.show_video(ui, theme),
        }
    }

    fn show_overview(&self, ui: &mut Ui, theme: UiTheme) {
        callout(
            ui,
            theme,
            "QUICK START",
            "Connect a server, create a group, turn on location, and place a marker.",
        );
        heading(ui, theme, "First run");
        step(
            ui,
            theme,
            1,
            "Find the map toolbar",
            "The guide is built into the app and is available from the map toolbar.",
        );
        step(
            ui,
            theme,
            2,
            "Connect a server",
            "Open Servers. Felrax servers and ATAK servers are separate lists.",
        );
        step(
            ui,
            theme,
            3,
            "Create a group",
            "Open Groups, choose Add, give the group a name, and add the people or devices that need the data.",
        );
        step(
            ui,
            theme,
            4,
            "Set your position",
            "Open Settings, then Location. Enable location, choose a source and an update interval, and check that your PLI appears.",
        );
        step(
            ui,
            theme,
            5,
            "Send a map object",
            "Use Add to Map for a point, symbol, text, circle, rectangle, or line. Select a group before sharing it.",
        );
        heading(ui, theme, "Remember");
        bullet(
            ui,
            theme,
            "A server is the connection. A group is the list of recipients.",
        );
        bullet(
            ui,
            theme,
            "A PLI is your live position. A marker is an object that you place on the map.",
        );
        platform_note(ui, theme, GUIDE_PLATFORM);
        guide_link(
            ui,
            theme,
            "Open Servers",
            UiIcon::NetworkWeb,
            Panel::Servers,
            &self.menu_state,
        );
        guide_link(
            ui,
            theme,
            "Open Settings",
            UiIcon::Settings,
            Panel::Settings,
            &self.menu_state,
        );
    }

    fn show_felrax_server(&self, ui: &mut Ui, theme: UiTheme) {
        callout(
            ui,
            theme,
            "FELRAX SERVER",
            "Use Servers, then Felrax. A public server and your own server use the same fields in the app.",
        );
        heading(ui, theme, "Connect to a Felrax server");
        step(
            ui,
            theme,
            1,
            "Open the server list",
            "Open Servers from the map toolbar. Select Felrax and choose Add.",
        );
        step(
            ui,
            theme,
            2,
            "Enter the address",
            "Give the entry a name and enter the base URL, for example https://felrax.example.net. Do not add a REST path or a token to the URL.",
        );
        step(
            ui,
            theme,
            3,
            "Add the token",
            "Paste the access token from the server operator. If there is a subscription token, put it in its own field. Keep both tokens private.",
        );
        step(
            ui,
            theme,
            4,
            "Enable and test",
            "Save and enable the entry. Online means the connection works; it does not add you to a group automatically.",
        );
        heading(ui, theme, "Run your own server");
        bullet(
            ui,
            theme,
            "From the repository, run `cd server` and then `docker compose up --build`.",
        );
        bullet(
            ui,
            theme,
            "Give the service a stable hostname. Use TLS and allow the port through the firewall or VPN.",
        );
        bullet(
            ui,
            theme,
            "Create an access token for each user. Add a subscription token only if your deployment uses subscriptions.",
        );
        bullet(
            ui,
            theme,
            "Use the same base URL on every device. A LAN-only server requires every device to be on that LAN or its VPN.",
        );
        code_block(ui, theme, "Example endpoint\nhttps://felrax.example.net");
        platform_note(ui, theme, GUIDE_PLATFORM);
        guide_link(
            ui,
            theme,
            "Open Felrax servers",
            UiIcon::NetworkWeb,
            Panel::Servers,
            &self.menu_state,
        );
    }

    fn show_tak_server(&self, ui: &mut Ui, theme: UiTheme) {
        callout(
            ui,
            theme,
            "ATAK SERVER",
            "Use Servers, then ATAK. An ATAK server is separate from a Felrax server and from Felrax groups.",
        );
        heading(ui, theme, "Connect to a TAK server");
        step(
            ui,
            theme,
            1,
            "Get the server details",
            "Ask for the host, port, TLS setting, and certificate package. Port 8089 is common, but use the operator's value.",
        );
        step(
            ui,
            theme,
            2,
            "Create the entry",
            "Open Servers, choose ATAK, and choose Add. Enter the host and port, select SSL when required, and name the entry.",
        );
        step(
            ui,
            theme,
            3,
            "Import certificates",
            "On Android, use the certificate import action when the operator gives you a package. Keep the package private.",
        );
        step(
            ui,
            theme,
            4,
            "Enable and test",
            "Enable the entry and check its status. If TLS fails, check the host name, port, device clock, certificate chain, and VPN.",
        );
        heading(ui, theme, "Run your own TAK server");
        bullet(
            ui,
            theme,
            "Set up a TAK-compatible server with a TLS listener and device certificates.",
        );
        bullet(
            ui,
            theme,
            "Keep the listener behind the network boundary you intend to use, normally a private network or VPN.",
        );
        bullet(
            ui,
            theme,
            "Give users the host, port, certificate package, and renewal instructions. Revoke a device when it is lost.",
        );
        platform_note(ui, theme, GUIDE_PLATFORM);
        guide_link(
            ui,
            theme,
            "Open ATAK servers",
            UiIcon::NetworkWeb,
            Panel::Servers,
            &self.menu_state,
        );
    }

    fn show_groups(&self, ui: &mut Ui, theme: UiTheme) {
        callout(
            ui,
            theme,
            "GROUPS CHOOSE THE RECIPIENTS",
            "A group decides who receives position, chat, and map objects. A server connection alone does not share your location.",
        );
        heading(ui, theme, "Create a group");
        step(
            ui,
            theme,
            1,
            "Open Groups and choose Add",
            "Choose Groups in the map toolbar. Enter a short name that is easy to recognize.",
        );
        step(
            ui,
            theme,
            2,
            "Choose the protocol",
            "Keep the default unless your team needs another protocol. The protocol controls how membership and messages are protected.",
        );
        step(
            ui,
            theme,
            3,
            "Add members",
            "Select devices or use the invite flow shown by the app. A pending member is not active until the invite is accepted.",
        );
        step(
            ui,
            theme,
            4,
            "Choose what is shared",
            "Use the group controls to enable the group, allow location sending, and choose whether this group receives your PLI.",
        );
        heading(ui, theme, "Good practice");
        bullet(
            ui,
            theme,
            "Use one group per audience or mission. The same server can carry several groups.",
        );
        bullet(
            ui,
            theme,
            "Check the members before sending a sensitive marker. Remove lost devices.",
        );
        bullet(
            ui,
            theme,
            "Open chat from a group row. The Groups badge shows unread messages and invitations.",
        );
        guide_link(
            ui,
            theme,
            "Open Groups",
            UiIcon::Users,
            Panel::Groups,
            &self.menu_state,
        );
    }

    fn show_location(&self, ui: &mut Ui, theme: UiTheme) {
        callout(
            ui,
            theme,
            "PLI: POSITION LOCATION INFORMATION",
            "A PLI is your current position. Felrax sends it only when location is enabled and the selected group allows it.",
        );
        heading(ui, theme, "Location sources");
        bullet(
            ui,
            theme,
            "Auto: use the platform's preferred source. Start here if you are unsure.",
        );
        bullet(
            ui,
            theme,
            "Native: use the desktop or Android location service.",
        );
        bullet(
            ui,
            theme,
            "GNSS: use satellite positioning where supported. It may need a clear view of the sky.",
        );
        bullet(
            ui,
            theme,
            "Serial: use a GPS connected to a serial port. Set the port and baud rate.",
        );
        bullet(
            ui,
            theme,
            "Radio: use GNSS data from the configured radio port.",
        );
        bullet(
            ui,
            theme,
            "Network: use the operating system or network location provider.",
        );
        bullet(
            ui,
            theme,
            "Manual: tap the map to set a test position. It is not a live sensor.",
        );
        heading(ui, theme, "Reporting rate");
        rate_card(
            ui,
            theme,
            "Realtime",
            "1 s",
            "updates every second; highest battery use",
        );
        rate_card(ui, theme, "Very fast", "30 s", "updates every 30 seconds");
        rate_card(ui, theme, "Fast", "1 min", "frequent updates");
        rate_card(ui, theme, "Default", "5 min", "normal balance");
        rate_card(ui, theme, "Slow", "10 min", "less traffic and battery use");
        rate_card(
            ui,
            theme,
            "Battery saver",
            "15 min",
            "for devices that spend more time idle",
        );
        rate_card(ui, theme, "Manual", "custom", "uses the value you enter");
        heading(ui, theme, "Other location controls");
        bullet(
            ui,
            theme,
            "Power mode controls sensor wakeups and background behavior. It is separate from the reporting rate.",
        );
        bullet(
            ui,
            theme,
            "Smart movement can skip unchanged positions. Turn it off when testing regular updates.",
        );
        bullet(
            ui,
            theme,
            "PLI symbol style changes how your position looks on the map. It does not change the position itself.",
        );
        platform_note(ui, theme, GUIDE_PLATFORM);
        guide_link(
            ui,
            theme,
            "Open Location settings",
            UiIcon::Crosshair,
            Panel::Settings,
            &self.menu_state,
        );
    }

    fn show_markers(&self, ui: &mut Ui, theme: UiTheme) {
        callout(
            ui,
            theme,
            "MAP OBJECTS",
            "Choose Add to Map, select an object, place it, edit it, and share it with a group.",
        );
        heading(ui, theme, "What you can place");
        bullet(ui, theme, "Dot: a simple point.");
        bullet(ui, theme, "Text: a label with a chosen size.");
        bullet(
            ui,
            theme,
            "MilSymbol: a military symbol with SIDC and optional text.",
        );
        bullet(
            ui,
            theme,
            "Phosphor icon: an icon marker with a label, color, and size.",
        );
        bullet(
            ui,
            theme,
            "Circle or rectangle: a measured area around the placement point.",
        );
        bullet(
            ui,
            theme,
            "Line or military graphic: a multi-point drawing. Finish it from the placement controls.",
        );
        heading(ui, theme, "Send a marker safely");
        step(
            ui,
            theme,
            1,
            "Pick the object",
            "Choose Add to Map. On touch devices, use one tap at a time and use the placement controls to finish or cancel a line.",
        );
        step(
            ui,
            theme,
            2,
            "Set the details",
            "Set the symbol, label, color, size, or geometry. Reopen it from Map Objects when you need to edit it.",
        );
        step(
            ui,
            theme,
            3,
            "Choose the group",
            "Choose the group. Check that the group is enabled and the server is online.",
        );
        step(
            ui,
            theme,
            4,
            "Check delivery",
            "Use Network monitor to check the connection. Map Objects only controls your local copy.",
        );
        heading(ui, theme, "Images");
        callout(
            ui,
            theme,
            "CURRENT LIMITATION",
            "The current map composer does not have an image attachment button. Use a marker for the location or Video stream for live imagery.",
        );
        guide_link(
            ui,
            theme,
            "Open Add to Map",
            UiIcon::MapPin,
            Panel::Marker,
            &self.menu_state,
        );
        guide_link(
            ui,
            theme,
            "Open Map Objects",
            UiIcon::Stack,
            Panel::MapObjects,
            &self.menu_state,
        );
    }

    fn show_settings(&self, ui: &mut Ui, theme: UiTheme) {
        callout(
            ui,
            theme,
            "SETTINGS",
            "Most settings are saved in your encrypted profile.",
        );
        heading(ui, theme, "Identity and profile");
        bullet(
            ui,
            theme,
            "Call sign: the name other users see beside your PLI and group activity.",
        );
        bullet(
            ui,
            theme,
            "Profile storage: Felrax saves your identity, groups, servers, map preferences, and guide choice.",
        );
        heading(ui, theme, "Location");
        bullet(
            ui,
            theme,
            "Location enabled, source, reporting rate, power mode, smart movement, manual interval, and PLI symbol control your position updates.",
        );
        bullet(
            ui,
            theme,
            "Coordinate format changes the display only: latitude/longitude, degrees/minutes, MGRS, or UTM.",
        );
        heading(ui, theme, "Map and display");
        bullet(
            ui,
            theme,
            "Map tiles chooses the online or local map source. Tile cache limit controls the cache size.",
        );
        bullet(
            ui,
            theme,
            "Map controls, the information overlay, scale bar, grid, favorites, and FPS widget control what is shown on the map.",
        );
        bullet(
            ui,
            theme,
            "Confirm map-object delete asks before removing an object. Keep it on if the map is shared.",
        );
        heading(ui, theme, "Network");
        bullet(
            ui,
            theme,
            "Edit Felrax and ATAK server entries from Servers. The saved entries are part of your profile.",
        );
        bullet(
            ui,
            theme,
            "The local replay/cache option restores recent local server state after a restart.",
        );
        if GUIDE_PLATFORM == GuidePlatform::Android {
            heading(ui, theme, "Android checklist");
            bullet(
                ui,
                theme,
                "Allow location permission. Allow background location when Android asks for it.",
            );
            bullet(
                ui,
                theme,
                "Allow camera permission before starting a stream. Disable battery restrictions that stop Felrax in the background.",
            );
            bullet(
                ui,
                theme,
                "Use the orientation setting exposed by this Android build.",
            );
        } else {
            heading(ui, theme, "Desktop checklist");
            bullet(
                ui,
                theme,
                "Allow the OS location service and check that the provider is available.",
            );
            bullet(
                ui,
                theme,
                "For GNSS or serial inputs, check the port, permissions, and baud rate first.",
            );
        }
        guide_link(
            ui,
            theme,
            "Open Settings",
            UiIcon::Settings,
            Panel::Settings,
            &self.menu_state,
        );
    }

    fn show_video(&self, ui: &mut Ui, theme: UiTheme) {
        callout(
            ui,
            theme,
            "VIDEO STREAMS",
            "Camera Feed has Stream and Receive views. The selected group receives the stream announcement.",
        );
        heading(ui, theme, "Publish a stream");
        step(
            ui,
            theme,
            1,
            "Open Camera Feed and choose Stream",
            "Select a camera and the group that should receive the stream.",
        );
        step(
            ui,
            theme,
            2,
            "Choose a route",
            "Use the route shown by the build. WebRTC is usually easier through NAT. RTP or UDP needs a reachable network.",
        );
        step(
            ui,
            theme,
            3,
            "Set the quality",
            "Choose the camera, resolution, bitrate, and frame rate your connection can handle.",
        );
        step(
            ui,
            theme,
            4,
            "Start and stop",
            "Start after the group and server are ready. Stop the stream when you are finished.",
        );
        heading(ui, theme, "Watch a stream");
        bullet(
            ui,
            theme,
            "Open Camera Feed and choose Receive. Select an active stream to open the viewer.",
        );
        bullet(
            ui,
            theme,
            "If there is no video, check the network, firewall or VPN, codec support, and whether the sender is still streaming.",
        );
        bullet(
            ui,
            theme,
            "On Android, check camera permission and battery restrictions. On desktop, check the selected camera and capture permission.",
        );
        #[cfg(not(target_arch = "wasm32"))]
        guide_link(
            ui,
            theme,
            "Open Camera Feed",
            UiIcon::Camera,
            Panel::Camera,
            &self.menu_state,
        );
        #[cfg(target_arch = "wasm32")]
        callout(
            ui,
            theme,
            "BROWSER NOTE",
            "The native camera panel is not available in this build. Use a desktop or Android build for camera streaming.",
        );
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

    Area::new(Id::new("guide_first_launch_backdrop"))
        .order(Order::Foreground)
        .fixed_pos(screen.min)
        .show(ctx, |ui| {
            let (rect, response) = ui.allocate_exact_size(screen.size(), Sense::click());
            ui.painter().rect_filled(rect, 0.0, theme.modal_scrim);
            if response.clicked() {
                profile_store.edit(|profile| profile.settings.guide_tour_seen = true);
                decision = true;
            }
        });

    Area::new(Id::new("guide_first_launch_dialog"))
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
                            ui.label(RichText::new("Open the field guide").size(FM).color(theme.text_muted));
                        });
                    });
                    ui.add_space(S14);
                    ui.label(RichText::new("Learn how to connect servers, create groups, share your position, place map objects, use settings, and stream video.").size(FM).color(theme.text));
                    ui.add_space(S8);
                    callout(ui, theme, "COMPILED FOR THIS DEVICE", "Desktop builds show desktop controls. Android builds show touch and mobile permission guidance.");
                    ui.add_space(S16);
                    let width = ui.available_width();
                    let gap = S8;
                    let button_width = ((width - gap) * 0.5).max(1.0);
                    let (row, _) = ui.allocate_exact_size(vec2(width, BUTTON_H_LARGE), Sense::hover());
                    let later = Rect::from_min_size(row.min, vec2(button_width, BUTTON_H_LARGE));
                    let start = Rect::from_min_size(pos2(later.right() + gap, row.top()), vec2(button_width, BUTTON_H_LARGE));
                    if ComponentButtons::button(ui, later, theme, "Not now", Id::new("guide_first_launch_later"), ButtonVariant::Secondary, ButtonContent::Text, true) {
                        profile_store.edit(|profile| profile.settings.guide_tour_seen = true);
                        decision = true;
                    }
                    if ComponentButtons::button(ui, start, theme, "Open guide", Id::new("guide_first_launch_start"), ButtonVariant::Primary, ButtonContent::IconLeading(UiIcon::Guide), true) {
                        profile_store.edit(|profile| profile.settings.guide_tour_seen = true);
                        menu_state.write().open_panel(Panel::Guide);
                        decision = true;
                    }
                });
        });

    decision
}

fn heading(ui: &mut Ui, theme: UiTheme, text: &str) {
    ui.add_space(S10);
    ui.label(
        RichText::new(text)
            .size(FHEADER)
            .strong()
            .color(theme.section),
    );
    ui.add_space(S6);
}

fn bullet(ui: &mut Ui, theme: UiTheme, text: &str) {
    ui.horizontal_top(|ui| {
        ui.label(RichText::new("-").size(FM).color(theme.primary));
        ui.label(RichText::new(text).size(FM).color(theme.text));
    });
    ui.add_space(S4);
}

fn step(ui: &mut Ui, theme: UiTheme, number: u8, title: &str, body: &str) {
    ui.horizontal_top(|ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(28.0, 28.0), Sense::hover());
        ui.painter()
            .circle_filled(rect.center(), 14.0, theme.primary_soft);
        ui.painter().text(
            rect.center(),
            Align2::CENTER_CENTER,
            number.to_string(),
            FontId::proportional(FM),
            theme.primary,
        );
        ui.add_space(S8);
        ui.vertical(|ui| {
            ui.label(RichText::new(title).size(FM).strong().color(theme.text));
            ui.label(RichText::new(body).size(FM).color(theme.text_muted));
        });
    });
    ui.add_space(S10);
}

fn callout(ui: &mut Ui, theme: UiTheme, title: &str, body: &str) {
    Frame::new()
        .fill(theme.primary_soft)
        .stroke(Stroke::new(SW, theme.border_active))
        .corner_radius(R10)
        .inner_margin(Margin::same(12))
        .show(ui, |ui| {
            ui.label(RichText::new(title).size(F9).strong().color(theme.primary));
            ui.add_space(S4);
            ui.label(RichText::new(body).size(FM).color(theme.text));
        });
    ui.add_space(S8);
}

fn code_block(ui: &mut Ui, theme: UiTheme, text: &str) {
    Frame::new()
        .fill(theme.rail)
        .stroke(Stroke::new(SW, theme.border))
        .corner_radius(R8)
        .inner_margin(Margin::same(10))
        .show(ui, |ui| {
            ui.label(
                RichText::new(text)
                    .monospace()
                    .size(FMONO)
                    .color(theme.text),
            );
        });
    ui.add_space(S8);
}

fn rate_card(ui: &mut Ui, theme: UiTheme, name: &str, rate: &str, detail: &str) {
    Frame::new()
        .fill(theme.card)
        .stroke(Stroke::new(SW, theme.border))
        .corner_radius(R8)
        .inner_margin(Margin::same(9))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(name).size(FM).strong().color(theme.text));
                ui.add_space(S8);
                ui.label(RichText::new(rate).size(FS).strong().color(theme.primary));
            });
            ui.label(RichText::new(detail).size(FS).color(theme.text_muted));
        });
    ui.add_space(S4);
}

fn platform_note(ui: &mut Ui, theme: UiTheme, platform: GuidePlatform) {
    let (title, text) = match platform {
        GuidePlatform::Desktop => (
            "DESKTOP",
            "Use the mouse for map placement, system or serial location providers, and the camera device selector.",
        ),
        GuidePlatform::Android => (
            "ANDROID",
            "Allow location and camera permissions, use touch placement, and check battery restrictions before a background mission.",
        ),
    };
    callout(ui, theme, title, text);
}

fn guide_link(
    ui: &mut Ui,
    theme: UiTheme,
    label: &str,
    icon: UiIcon,
    panel: Panel,
    menu_state: &UiStateHandle,
) {
    let width = ui.available_width().min(260.0).max(1.0);
    let (rect, _) = ui.allocate_exact_size(vec2(width, BUTTON_H_REGULAR), Sense::hover());
    if ComponentButtons::button(
        ui,
        rect,
        theme,
        label,
        Id::new(("guide_link", panel)),
        ButtonVariant::Secondary,
        ButtonContent::IconLeading(icon),
        true,
    ) {
        menu_state.write().open_panel(panel);
    }
    ui.add_space(S6);
}
