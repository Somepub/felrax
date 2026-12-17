use super::{
    Align2, ButtonContent, ButtonVariant, Color32, ComponentButtons, ComponentDisplay,
    ComponentIcons, FM, FMONO, FontId, R10, Rect, S8, SW, Sense, Stroke, StrokeKind, Ui, UiIcon,
    UiTheme, pos2, short_device_id, vec2,
};
use crate::ui::components::ButtonSpec;
use felrax_core::group::discovery::NearbyDevice;
use felrax_core::text::ellipsize;

pub(in crate::ui::panels::groups) fn discovered_device_row(
    ui: &mut Ui,
    theme: UiTheme,
    device: &NearbyDevice,
) -> bool {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(width, 58.0), Sense::hover());

    ui.painter().rect_filled(rect, R10, theme.card);
    ui.painter()
        .rect_stroke(rect, R10, Stroke::new(SW, theme.border), StrokeKind::Inside);

    let avatar_center = pos2(rect.left() + 24.0, rect.center().y);
    let avatar_bg = Color32::from_rgba_unmultiplied(255, 255, 255, 15);
    ui.painter().circle_filled(avatar_center, 18.0, avatar_bg);
    ui.painter()
        .circle_stroke(avatar_center, 18.0, Stroke::new(SW, theme.border));
    ComponentIcons::paint(ui, avatar_center, UiIcon::WifiHigh, theme.text_muted, 14.0);

    let text_left = rect.left() + 52.0;
    let button_rect = Rect::from_min_size(
        pos2(rect.right() - 86.0, rect.center().y - 15.0),
        vec2(74.0, 30.0),
    );
    let name_rect = Rect::from_min_max(
        pos2(text_left, rect.top() + 6.0),
        pos2(button_rect.left() - S8, rect.top() + 31.0),
    );
    let display_name = ellipsize(
        &device.display_name,
        ((name_rect.width() / 7.5).floor() as usize).max(2),
    );
    ui.painter().with_clip_rect(name_rect).text(
        pos2(text_left, rect.top() + 19.0),
        Align2::LEFT_CENTER,
        display_name,
        FontId::proportional(FM),
        theme.text,
    );

    let short_id = short_device_id(&device.device_id);
    ui.painter().text(
        pos2(text_left, rect.top() + 40.0),
        Align2::LEFT_CENTER,
        short_id,
        FontId::monospace(FMONO),
        Color32::from_rgba_unmultiplied(255, 255, 255, 80),
    );

    let name_response = ui.interact(
        name_rect,
        ui.scope_id()
            .with(("discovered_device_name", &device.device_id)),
        Sense::click(),
    );
    ComponentDisplay::hover_or_tap_tooltip(
        ui,
        &name_response,
        ui.scope_id()
            .with(("discovered_device_name_tooltip", &device.device_id)),
        &device.display_name,
    );
    let btn_response = ComponentButtons::button_response(
        ui,
        ButtonSpec {
            rect: button_rect,
            theme,
            label: "Invite",
            id: ui.scope_id().with(("device_invite", &device.device_id)),
            variant: ButtonVariant::Secondary,
            content: ButtonContent::IconLeading(UiIcon::UserPlus),
            enabled: true,
        },
    );

    btn_response.clicked()
}

pub(in crate::ui::panels::groups) fn selectable_discovered_device_row(
    ui: &mut Ui,
    theme: UiTheme,
    device: &NearbyDevice,
    selected: bool,
) -> bool {
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(vec2(width, 58.0), Sense::click());
    let fill = if selected {
        Color32::from_rgba_unmultiplied(74, 222, 128, 12)
    } else if response.hovered() {
        theme.secondary_hover
    } else {
        theme.card
    };
    let border = if selected {
        Color32::from_rgba_unmultiplied(126, 210, 150, 130)
    } else {
        theme.border
    };
    ui.painter().rect_filled(rect, R10, fill);
    ui.painter()
        .rect_stroke(rect, R10, Stroke::new(SW, border), StrokeKind::Inside);

    let avatar_center = pos2(rect.left() + 24.0, rect.center().y);
    ui.painter().circle_filled(
        avatar_center,
        18.0,
        Color32::from_rgba_unmultiplied(255, 255, 255, 15),
    );
    ui.painter()
        .circle_stroke(avatar_center, 18.0, Stroke::new(SW, theme.border));
    ComponentIcons::paint(ui, avatar_center, UiIcon::WifiHigh, theme.text_muted, 14.0);

    let text_left = rect.left() + 52.0;
    let button_rect = Rect::from_min_size(
        pos2(rect.right() - 86.0, rect.center().y - 15.0),
        vec2(74.0, 30.0),
    );
    let name_rect = Rect::from_min_max(
        pos2(text_left, rect.top() + 6.0),
        pos2(button_rect.left() - S8, rect.top() + 31.0),
    );
    let display_name = ellipsize(
        &device.display_name,
        ((name_rect.width() / 7.5).floor() as usize).max(2),
    );
    ui.painter().with_clip_rect(name_rect).text(
        pos2(text_left, rect.top() + 19.0),
        Align2::LEFT_CENTER,
        display_name,
        FontId::proportional(FM),
        theme.text,
    );
    let short_id = short_device_id(&device.device_id);
    ui.painter().text(
        pos2(text_left, rect.top() + 40.0),
        Align2::LEFT_CENTER,
        short_id,
        FontId::monospace(FMONO),
        theme.text_muted,
    );

    ComponentDisplay::hover_or_tap_tooltip(
        ui,
        &response,
        ui.scope_id()
            .with(("new_group_device_name", &device.device_id)),
        &device.display_name,
    );

    let button_response = ComponentButtons::button_response(
        ui,
        ButtonSpec {
            rect: button_rect,
            theme,
            label: if selected { "Added" } else { "Add" },
            id: ui
                .scope_id()
                .with(("new_group_device_add", &device.device_id)),
            variant: if selected {
                ButtonVariant::Selected
            } else {
                ButtonVariant::Secondary
            },
            content: ButtonContent::IconLeading(if selected {
                UiIcon::Check
            } else {
                UiIcon::UserPlus
            }),
            enabled: true,
        },
    );

    response.clicked() || button_response.clicked()
}
