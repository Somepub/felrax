use super::{
    Align2, FM, FontId, LocationOptionState, R8, Rect, SW, Stroke, StrokeKind, Ui, UiTheme, pos2,
    vec2,
};
use eframe::egui::Sense;

pub(in crate::ui::panels::settings::sections) fn location_option_card(
    ui: &mut Ui,
    theme: UiTheme,
    option: LocationOptionState<'_>,
) -> bool {
    let LocationOptionState {
        width,
        selected,
        enabled,
        title,
        subtitle,
        badge,
    } = option;
    let header_only = subtitle.is_empty() && badge.is_empty();
    let title_size = if (cfg!(target_os = "android") || cfg!(target_arch = "wasm32"))
        && title.chars().count() >= 12
    {
        10.0
    } else {
        FM
    };
    let title_y = if header_only { 13.0 } else { 11.0 };
    let title_width = (width - 24.0 - if badge.is_empty() { 0.0 } else { 38.0 }).max(1.0);
    let title_galley = ui.painter().layout(
        title.to_owned(),
        FontId::proportional(title_size),
        theme.text,
        title_width,
    );
    let subtitle_galley = (!subtitle.is_empty()).then(|| {
        ui.painter().layout(
            subtitle.to_owned(),
            FontId::proportional(9.0),
            theme.text_muted,
            (width - 24.0).max(1.0),
        )
    });
    let subtitle_y = subtitle_galley
        .as_ref()
        .map(|_| (title_y + title_galley.size().y + 4.0).max(35.0));
    let min_height: f32 = if header_only { 42.0 } else { 64.0 };
    let content_height = subtitle_galley
        .as_ref()
        .zip(subtitle_y)
        .map_or(title_y + title_galley.size().y + 10.0, |(galley, y)| {
            y + galley.size().y + 10.0
        });
    let height = min_height.max(content_height);
    let (rect, response) = ui.allocate_exact_size(
        vec2(width, height),
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    let fill = if selected {
        theme.group_row_active
    } else {
        theme.card
    };
    let border = if selected {
        theme.accent_green
    } else {
        theme.primary_soft
    };
    ui.painter().rect(
        rect,
        R8,
        fill,
        Stroke::new(if selected { 1.5 } else { SW }, border),
        StrokeKind::Inside,
    );
    let text_color = if enabled {
        if selected {
            theme.accent_green
        } else {
            theme.text
        }
    } else {
        theme.text_muted
    };
    ui.painter().galley(
        rect.left_top() + vec2(12.0, title_y),
        title_galley,
        text_color,
    );
    if let (Some(galley), Some(y)) = (subtitle_galley, subtitle_y) {
        ui.painter().galley(
            rect.left_top() + vec2(12.0, y),
            galley,
            if enabled {
                theme.text_muted
            } else {
                theme.text_muted.gamma_multiply(0.65)
            },
        );
    }
    if !badge.is_empty() {
        let badge_rect = Rect::from_min_size(
            pos2(rect.right() - 42.0, rect.top() + 10.0),
            vec2(32.0, 18.0),
        );
        ui.painter().rect(
            badge_rect,
            8.0,
            if selected {
                theme.primary_soft
            } else {
                theme.secondary
            },
            Stroke::new(SW, theme.border),
            StrokeKind::Inside,
        );
        ui.painter().text(
            badge_rect.center(),
            Align2::CENTER_CENTER,
            badge,
            FontId::proportional(8.0),
            text_color,
        );
    }
    response.clicked()
}
