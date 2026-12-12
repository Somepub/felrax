use crate::ui::components::{
    ComponentButtons, ComponentDisplay, ComponentIcons, UiIcon, UiTheme,
    tokens::{
        F9, FM, FS, R5, R7, R8, S2, S4, S6, S8, S10, S12, S14, S16, S20, S28, S30, S40, S56,
        SECTION_ICON, SW,
    },
};
use eframe::egui::{Align2, FontId, Id, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use felrax_core::{
    platform::plugins::{InstalledPlugin, PluginLifecycleStatus},
    plugin::{PluginManagedPlugin, PluginManagedState, RegisteredPlugin, capability},
    text::ellipsize,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum PluginRowAction {
    None,
    Toggle,
    Uninstall,
}

fn paint_capabilities(ui: &mut Ui, rect: Rect, capabilities: &[String], theme: UiTheme) {
    ui.painter().line_segment(
        [
            pos2(rect.left(), rect.top() - S4),
            pos2(rect.right(), rect.top() - S4),
        ],
        Stroke::new(SW, theme.border_soft),
    );
    let mut x = rect.left();
    let mut y = rect.top();
    let font = FontId::monospace(F9);
    for capability in capabilities {
        let text_width = ui
            .painter()
            .layout_no_wrap(capability.clone(), font.clone(), theme.text_muted)
            .size()
            .x;
        let width = (text_width + S10).min(rect.width());
        if x > rect.left() && x + width > rect.right() {
            x = rect.left();
            y += 22.0;
        }
        if y + 18.0 > rect.bottom() {
            break;
        }
        let chip = Rect::from_min_size(pos2(x, y), vec2(width, 18.0));
        ui.painter().rect_filled(chip, R5, theme.bg);
        ui.painter()
            .rect_stroke(chip, R5, Stroke::new(SW, theme.border), StrokeKind::Inside);
        ui.painter()
            .with_clip_rect(chip.shrink2(vec2(S4, 0.0)))
            .text(
                chip.center(),
                Align2::CENTER_CENTER,
                capability,
                font.clone(),
                theme.text_muted,
            );
        x += width + S6;
    }
}

fn plugin_icon(ui: &mut Ui, rect: Rect, theme: UiTheme, enabled: bool) {
    ui.painter().rect_filled(
        rect,
        R7,
        if enabled {
            theme.primary_soft
        } else {
            theme.secondary
        },
    );
    ComponentIcons::paint(
        ui,
        rect.center(),
        UiIcon::Puzzle,
        if enabled {
            theme.accent_green
        } else {
            theme.text_muted
        },
        SECTION_ICON,
    );
}

pub(super) fn is_embedded_plugin(plugin: &PluginManagedPlugin) -> bool {
    plugin.version.eq_ignore_ascii_case("javascript")
        || plugin.version.eq_ignore_ascii_case("embedded")
        || plugin
            .detail
            .as_deref()
            .is_some_and(|detail| detail.contains("Embedded WebView"))
}

pub(super) fn managed_plugin_enabled(plugin: &PluginManagedPlugin, transport_active: bool) -> bool {
    plugin.enabled
        || plugin.sessions > 0
        || (transport_active
            && plugin
                .capabilities
                .iter()
                .any(|value| value == capability::NETWORK_TRANSPORT))
        || matches!(
            plugin.state,
            PluginManagedState::Starting | PluginManagedState::Running
        )
}

pub(super) fn managed_plugin_row(
    ui: &mut Ui,
    plugin: &PluginManagedPlugin,
    theme: UiTheme,
    transport_active: bool,
    allow_uninstall: bool,
) -> PluginRowAction {
    let row_height = 96.0;
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), row_height), Sense::click());
    let enabled = managed_plugin_enabled(plugin, transport_active);
    ui.painter().rect_filled(
        rect,
        R8,
        if response.hovered() {
            theme.card_hover
        } else {
            theme.card
        },
    );
    ui.painter()
        .rect_stroke(rect, R8, Stroke::new(SW, theme.border), StrokeKind::Inside);
    let icon_rect = Rect::from_min_size(pos2(rect.left() + S12, rect.top() + S14), vec2(S30, S30));
    plugin_icon(ui, icon_rect, theme, enabled);
    let toggle_right = rect.right() - S12;
    let trash_rect = Rect::from_min_size(
        pos2(toggle_right - 44.0 - S8 - S28, rect.top() + S14),
        vec2(S28, S28),
    );
    let uninstall = allow_uninstall
        && ComponentButtons::icon_button(
            ui,
            trash_rect,
            theme,
            UiIcon::Trash,
            Id::unique(("managed_plugin_uninstall", &plugin.plugin_id)),
        );
    let toggle_rect = Rect::from_min_size(
        pos2(
            if allow_uninstall {
                trash_rect.left() - 44.0 - S8
            } else {
                toggle_right - 44.0
            },
            rect.top() + S16 + S2,
        ),
        vec2(44.0, 26.0),
    );
    let toggle = ComponentButtons::toggle(
        ui,
        toggle_rect,
        theme,
        enabled,
        Id::unique(("managed_plugin_power", &plugin.plugin_id)),
        true,
    );
    let text_left = icon_rect.right() + S10;
    let text_right = toggle_rect.left() - S8;
    let title_rect = Rect::from_min_max(
        pos2(text_left, rect.top() + S8),
        pos2(text_right, rect.top() + S30),
    );
    ui.painter().with_clip_rect(title_rect).text(
        pos2(text_left, rect.top() + S20),
        Align2::LEFT_CENTER,
        ellipsize(
            &plugin.name,
            ((title_rect.width() / 7.5).floor() as usize).max(2),
        ),
        FontId::proportional(FM),
        theme.text,
    );
    let state = match plugin.state {
        PluginManagedState::Stopped => "stopped",
        PluginManagedState::Starting => "starting",
        PluginManagedState::Running => "running",
        PluginManagedState::Unresponsive => "unresponsive",
        PluginManagedState::Crashed => "crashed",
    };
    let activity = if plugin.sessions > 0 {
        format!(
            "{} session{}",
            plugin.sessions,
            if plugin.sessions == 1 { "" } else { "s" }
        )
    } else {
        state.to_owned()
    };
    let status_line = if allow_uninstall {
        format!("v{} · {activity}", plugin.version)
    } else if plugin.state == PluginManagedState::Running || plugin.sessions > 0 {
        "connected".to_owned()
    } else if enabled {
        "not connected".to_owned()
    } else {
        "disabled".to_owned()
    };
    ui.painter()
        .with_clip_rect(Rect::from_min_max(
            pos2(text_left, rect.top() + S30 + S2),
            pos2(text_right, rect.top() + S56),
        ))
        .text(
            pos2(text_left, rect.top() + S40 + S2 + 1.0),
            Align2::LEFT_CENTER,
            status_line,
            FontId::proportional(FS),
            if enabled {
                theme.accent_green
            } else {
                theme.text_muted
            },
        );
    paint_capabilities(
        ui,
        Rect::from_min_max(
            pos2(text_left, rect.top() + 64.0),
            pos2(rect.right() - S12, rect.top() + 86.0),
        ),
        &plugin.capabilities,
        theme,
    );
    if uninstall {
        PluginRowAction::Uninstall
    } else if toggle {
        PluginRowAction::Toggle
    } else {
        PluginRowAction::None
    }
}

pub(super) fn web_plugin_row(ui: &mut Ui, plugin: &RegisteredPlugin, theme: UiTheme) -> bool {
    let (rect, _response) =
        ui.allocate_exact_size(vec2(ui.available_width(), 96.0), Sense::hover());
    let enabled = plugin.enabled || plugin.connected;

    ui.painter().rect_filled(
        rect,
        R8,
        if _response.hovered() {
            theme.card_hover
        } else {
            theme.card
        },
    );
    ui.painter()
        .rect_stroke(rect, R8, Stroke::new(SW, theme.border), StrokeKind::Inside);

    let icon_rect = Rect::from_min_size(pos2(rect.left() + S12, rect.top() + S14), vec2(S30, S30));
    plugin_icon(ui, icon_rect, theme, enabled);

    let button_w = 44.0;
    let status_rect = Rect::from_min_size(
        pos2(rect.right() - 12.0 - button_w, rect.top() + 17.0),
        vec2(button_w, 26.0),
    );
    let text_left = icon_rect.right() + 10.0;
    let text_clip = Rect::from_min_max(
        pos2(text_left, rect.top()),
        pos2(status_rect.left() - S8, rect.bottom()),
    );

    ui.painter().with_clip_rect(text_clip).text(
        pos2(text_left, rect.top() + 20.0),
        Align2::LEFT_CENTER,
        &plugin.plugin_id,
        FontId::proportional(FM),
        theme.text,
    );

    let state_text = if !enabled {
        "disabled".to_owned()
    } else if plugin.connected {
        "connected".to_owned()
    } else {
        "not connected".to_owned()
    };
    let detail = state_text;
    ui.painter().with_clip_rect(text_clip).text(
        pos2(text_left, rect.top() + 43.0),
        Align2::LEFT_CENTER,
        detail,
        FontId::proportional(FS),
        if enabled {
            theme.accent_green
        } else {
            theme.text_muted
        },
    );

    paint_capabilities(
        ui,
        Rect::from_min_max(
            pos2(text_left, rect.top() + 64.0),
            pos2(rect.right() - S12, rect.top() + 86.0),
        ),
        &plugin.capabilities,
        theme,
    );
    ComponentButtons::toggle(
        ui,
        status_rect,
        theme,
        enabled,
        Id::unique(("web_plugin_power", plugin.plugin_id.clone())),
        true,
    )
}

pub(super) fn plugin_row(
    ui: &mut Ui,
    plugin: &InstalledPlugin,
    enabled: bool,
    status: &PluginLifecycleStatus,
    theme: UiTheme,
) -> PluginRowAction {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 96.0), Sense::hover());

    let fill = if response.hovered() {
        theme.card_hover
    } else {
        theme.card
    };

    ui.painter().rect_filled(rect, R8, fill);

    ui.painter()
        .rect_stroke(rect, R8, Stroke::new(SW, theme.border), StrokeKind::Inside);

    let icon_rect = Rect::from_min_size(pos2(rect.left() + S12, rect.top() + S14), vec2(S30, S30));
    plugin_icon(ui, icon_rect, theme, enabled);
    let text_left = icon_rect.right() + S10;

    let trash_rect = Rect::from_min_size(
        pos2(rect.right() - 38.0, rect.top() + 14.0),
        vec2(28.0, 28.0),
    );
    let uninstall_clicked = ComponentButtons::icon_button(
        ui,
        trash_rect,
        theme,
        UiIcon::Trash,
        Id::unique(("plugin_uninstall", plugin.id.clone())),
    );
    let status_rect = Rect::from_min_size(
        pos2(trash_rect.left() - 50.0, rect.top() + 17.0),
        vec2(44.0, 26.0),
    );

    let title_clip = Rect::from_min_max(
        pos2(text_left, rect.top() + 8.0),
        pos2(status_rect.left() - 10.0, rect.top() + 30.0),
    );

    let title_response = ui.interact(
        title_clip,
        ui.scope_id().with(("plugin_name", plugin.id.clone())),
        Sense::hover(),
    );
    let display_name = ellipsize(
        &plugin.name,
        ((title_clip.width() / 7.5).floor() as usize).max(2),
    );
    ui.painter().with_clip_rect(title_clip).text(
        pos2(text_left, rect.top() + 20.0),
        Align2::LEFT_CENTER,
        display_name,
        FontId::proportional(FM),
        theme.text,
    );
    ComponentDisplay::hover_or_tap_tooltip(
        ui,
        &title_response,
        ui.scope_id()
            .with(("plugin_name_tooltip", plugin.id.clone())),
        &plugin.name,
    );

    let version_text = format!("v{}", plugin.version);

    let desc_clip = Rect::from_min_max(
        pos2(text_left, rect.top() + 32.0),
        pos2(status_rect.left() - 10.0, rect.bottom() - 8.0),
    );

    let detail = if let Some(detail) = &status.detail {
        format!("{version_text} · {detail}")
    } else if status.sessions > 0 {
        format!(
            "{version_text} · {} session{}",
            status.sessions,
            if status.sessions == 1 { "" } else { "s" },
        )
    } else if plugin.capabilities.is_empty() {
        format!("{version_text} · no declared capabilities")
    } else {
        format!("{version_text} · waiting for connection",)
    };
    ui.painter().with_clip_rect(desc_clip).text(
        pos2(text_left, rect.top() + 43.0),
        Align2::LEFT_CENTER,
        detail,
        FontId::proportional(FS),
        if enabled {
            theme.accent_green
        } else {
            theme.text_muted
        },
    );

    let toggle_clicked = ComponentButtons::toggle(
        ui,
        status_rect,
        theme,
        enabled,
        Id::unique(("plugin_power", plugin.id.clone())),
        true,
    );

    paint_capabilities(
        ui,
        Rect::from_min_max(
            pos2(text_left, rect.top() + 64.0),
            pos2(rect.right() - S12, rect.top() + 86.0),
        ),
        &plugin.capabilities,
        theme,
    );
    if uninstall_clicked {
        PluginRowAction::Uninstall
    } else if toggle_clicked {
        PluginRowAction::Toggle
    } else {
        PluginRowAction::None
    }
}
