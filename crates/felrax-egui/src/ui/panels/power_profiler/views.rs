use super::sampling::ProfilerSnapshot;
use crate::ui::components::{
    ComponentIcons, UiIcon, UiTheme,
    tokens::{F9, FMONO, FS, R10, S10, S22, SECTION_ICON, SW},
};
use eframe::egui::{Color32, Frame, Layout, Margin, RichText, Stroke, Ui, Vec2, vec2};
use felrax_core::ui_profile;

pub(super) fn show_resource_load(ui: &mut Ui, theme: UiTheme, snapshot: &ProfilerSnapshot) {
    section_card(ui, theme, UiIcon::Pulse, "Resource load", |ui| {
        let cpu = snapshot
            .resources
            .cpu_percent
            .map(|value| value.clamp(0.0, 100.0));
        let memory = snapshot.resources.memory_bytes;
        let memory_cap = if ui_profile::compact_ui() {
            1.5 * 1024.0 * 1024.0 * 1024.0
        } else {
            2.0 * 1024.0 * 1024.0 * 1024.0
        };
        let network =
            (snapshot.network_rate_bytes as f32 / 1024.0 / 1024.0 * 100.0).clamp(0.0, 100.0);
        let location = if snapshot.location_enabled && snapshot.location.provider_enabled {
            match snapshot.interval_seconds {
                0..=1 => 100.0,
                2..=30 => 80.0,
                31..=60 => 60.0,
                61..=300 => 35.0,
                301..=600 => 20.0,
                _ => 10.0,
            }
        } else {
            0.0
        };
        resource_row(
            ui,
            theme,
            "CPU",
            cpu,
            cpu.map_or_else(|| "N/A".to_owned(), |value| format!("{value:.0}%")),
            theme.primary,
        );
        resource_row(
            ui,
            theme,
            "GPU",
            snapshot
                .resources
                .gpu_percent
                .map(|value| value.clamp(0.0, 100.0)),
            snapshot
                .resources
                .gpu_percent
                .map_or_else(|| "N/A".to_owned(), |value| format!("{value:.0}%")),
            theme.primary,
        );
        resource_row(
            ui,
            theme,
            "Memory",
            memory.map(|value| (value as f32 / memory_cap * 100.0).clamp(0.0, 100.0)),
            memory.map_or_else(|| "N/A".to_owned(), format_memory),
            theme.accent_green,
        );
        resource_row(
            ui,
            theme,
            "Network",
            Some(network),
            format_rate(snapshot.network_rate_bytes),
            theme.accent_green,
        );
        resource_row(
            ui,
            theme,
            "Location",
            Some(location),
            if location > 0.0 {
                snapshot.location.provider.label().to_owned()
            } else {
                "PAUSED".to_owned()
            },
            theme.primary,
        );
    });
}

pub(super) fn show_task_activity(ui: &mut Ui, theme: UiTheme, snapshot: &ProfilerSnapshot) {
    section_card(ui, theme, UiIcon::Stack, "Task activity", |ui| {
        let runtime = (snapshot.runtime_work_ms as f32 / 16.0 * 100.0).clamp(0.0, 100.0);
        let transport = (snapshot.transport_events as f32 / 8.0 * 100.0).clamp(0.0, 100.0);
        let runtime_queue =
            (snapshot.runtime_queued_events as f32 / 32.0 * 100.0).clamp(0.0, 100.0);
        let persistence = (snapshot.persistence_pending as f32 / 32.0 * 100.0).clamp(0.0, 100.0);
        task_row(
            ui,
            theme,
            "map-render",
            runtime,
            format!(
                "{} ms · wait {} ms",
                snapshot.runtime_work_ms, snapshot.runtime_wait_ms
            ),
        );
        task_row(
            ui,
            theme,
            "group protocol",
            snapshot.protocol_activity_percent,
            format!(
                "{} ms · q{}",
                snapshot.protocol_work_ms, snapshot.protocol_queued
            ),
        );
        task_row(
            ui,
            theme,
            "transport",
            transport,
            format!(
                "{} events · {}",
                snapshot.transport_events,
                format_rate(snapshot.network_rate_bytes)
            ),
        );
        task_row(
            ui,
            theme,
            "runtime queue",
            runtime_queue,
            format!("{} pending", snapshot.runtime_queued_events),
        );
        task_row(
            ui,
            theme,
            "persistence",
            persistence,
            format!(
                "{} pending · {}",
                snapshot.persistence_pending,
                if snapshot.persistence_pending == 0 {
                    "0 ms".to_owned()
                } else {
                    format!("{} ms", snapshot.persistence_last_flush_ms)
                }
            ),
        );
    });
}

pub(super) fn card(ui: &mut Ui, theme: UiTheme, add: impl FnOnce(&mut Ui)) {
    let margin = if ui_profile::compact_ui() { 10.0 } else { 16.0 };
    let content_width = (ui.available_width() - margin * 2.0).max(0.0);
    Frame::new()
        .fill(theme.card)
        .stroke(Stroke::new(SW, theme.border))
        .corner_radius(R10)
        .inner_margin(Margin::same(margin as i8))
        .show(ui, |ui| {
            ui.set_min_width(content_width);
            ui.set_max_width(content_width);
            add(ui);
        });
}

fn section_card(ui: &mut Ui, theme: UiTheme, icon: UiIcon, title: &str, add: impl FnOnce(&mut Ui)) {
    card(ui, theme, |ui| {
        ui.horizontal(|ui| {
            ComponentIcons::paint(
                ui,
                ui.cursor().left_center(),
                icon,
                theme.text_muted,
                SECTION_ICON,
            );
            ui.add_space(S22);
            ui.label(RichText::new(title).size(FS).strong().color(theme.text));
        });
        ui.add_space(S10);
        add(ui);
    });
}

fn resource_row(
    ui: &mut Ui,
    theme: UiTheme,
    label: &str,
    value: Option<f32>,
    text: String,
    _base_color: eframe::egui::Color32,
) {
    let compact = ui_profile::compact_ui();
    let label_width = if compact { 62.0 } else { 78.0 };
    let value_width = if compact { 76.0 } else { 92.0 };
    let row_width = ui.available_width().max(0.0);
    ui.allocate_ui_with_layout(
        Vec2::new(row_width, 20.0),
        Layout::left_to_right(eframe::egui::Align::Center),
        |ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            ui.add_sized(
                Vec2::new(label_width, 20.0),
                eframe::egui::Label::new(RichText::new(label).size(FS).color(theme.text_muted))
                    .truncate(),
            );
            let width = (row_width - label_width - value_width - 8.0).max(8.0);
            let (rect, _) = ui.allocate_exact_size(vec2(width, 6.0), eframe::egui::Sense::hover());
            ui.painter().rect_filled(rect, 3.0, theme.secondary);
            if let Some(value) = value {
                ui.painter().rect_filled(
                    eframe::egui::Rect::from_min_size(
                        rect.min,
                        vec2(rect.width() * (value / 100.0), rect.height()),
                    ),
                    3.0,
                    progress_color(theme, value),
                );
            }
            ui.add_sized(
                Vec2::new(value_width, 20.0),
                eframe::egui::Label::new(RichText::new(text).size(F9).strong().color(theme.text))
                    .truncate(),
            );
        },
    );
}

fn task_row(ui: &mut Ui, theme: UiTheme, label: &str, value: f32, text: String) {
    let compact = ui_profile::compact_ui();
    let label_width = if compact { 70.0 } else { 92.0 };
    let value_width = if compact { 78.0 } else { 100.0 };
    let row_width = ui.available_width().max(0.0);
    ui.allocate_ui_with_layout(
        Vec2::new(row_width, 20.0),
        Layout::left_to_right(eframe::egui::Align::Center),
        |ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            ui.add_sized(
                Vec2::new(label_width, 20.0),
                eframe::egui::Label::new(RichText::new(label).size(FMONO).color(theme.text_muted))
                    .truncate(),
            );
            let width = (row_width - label_width - value_width - 8.0).max(8.0);
            let (rect, _) = ui.allocate_exact_size(vec2(width, 5.0), eframe::egui::Sense::hover());
            ui.painter().rect_filled(rect, 3.0, theme.secondary);
            ui.painter().rect_filled(
                eframe::egui::Rect::from_min_size(
                    rect.min,
                    vec2(rect.width() * (value / 100.0), rect.height()),
                ),
                3.0,
                progress_color(theme, value),
            );
            ui.add_sized(
                Vec2::new(value_width, 20.0),
                eframe::egui::Label::new(RichText::new(text).size(F9).strong().color(theme.text))
                    .truncate(),
            );
        },
    );
}

fn progress_color(theme: UiTheme, value: f32) -> Color32 {
    if value >= 75.0 {
        theme.danger
    } else if value >= 50.0 {
        Color32::from_rgb(245, 190, 60)
    } else {
        theme.accent_green
    }
}

fn format_memory(bytes: u64) -> String {
    if bytes >= 1024 * 1024 {
        format!("{} MB", bytes / (1024 * 1024))
    } else {
        format!("{} KB", bytes / 1024)
    }
}

fn format_rate(bytes: u64) -> String {
    if bytes >= 1024 * 1024 {
        format!("{:.1} MB/s", bytes as f64 / 1024.0 / 1024.0)
    } else if bytes >= 1024 {
        format!("{:.1} KB/s", bytes as f64 / 1024.0)
    } else {
        format!("{} B/s", bytes)
    }
}
