use eframe::egui::{self, Color32, FontFamily, FontId, Label, RichText, Ui, pos2, vec2};
use egui_phosphor_icons::icons;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UiIcon {
    Puzzle,
    Refresh,
    Power,
    Close,
    Settings,
    Radio,
    MapPin,
    Check,
    Circle,
    Line,
    Rect,
    Text,
    Shield,
    Target,
    Pin,
    Cbrn,
    Camera,
    Stack,
    Users,
    Eye,
    NetworkWeb,
    Local,
}

fn phosphor_rt(icon: UiIcon) -> RichText {
    match icon {
        UiIcon::Puzzle => icons::PUZZLE_PIECE.regular(),
        UiIcon::Refresh => icons::ARROW_COUNTER_CLOCKWISE.regular(),
        UiIcon::Power => icons::POWER.regular(),
        UiIcon::Close => icons::X.regular(),
        UiIcon::Settings => icons::GEAR_SIX.regular(),
        UiIcon::Radio => icons::BROADCAST.regular(),
        UiIcon::MapPin => icons::MAP_PIN.regular(),
        UiIcon::Check => icons::CHECK.regular(),
        UiIcon::Circle => icons::CIRCLE.regular(),
        UiIcon::Line => icons::LINE_SEGMENT.regular(),
        UiIcon::Rect => icons::SQUARE.regular(),
        UiIcon::Text => icons::TEXT_T.regular(),
        UiIcon::Shield => icons::SHIELD.regular(),
        UiIcon::Target => icons::CROSSHAIR.regular(),
        UiIcon::Pin => icons::MAP_PIN.regular(),
        UiIcon::Cbrn => icons::WARNING.regular(),
        UiIcon::Camera => icons::VIDEO_CAMERA.regular(),
        UiIcon::Stack => icons::STACK.regular(),
        UiIcon::Users => icons::USERS_THREE.regular(),
        UiIcon::Eye => icons::EYE.regular(),
        UiIcon::NetworkWeb => icons::GLOBE.regular(),
        UiIcon::Local => icons::HARD_DRIVE.regular(),
    }
}

pub fn phosphor_icon(
    ui: &mut Ui,
    center: eframe::egui::Pos2,
    icon: UiIcon,
    color: Color32,
    size: f32,
) {
    let rt = phosphor_rt(icon).color(color).size(size);
    let rect = eframe::egui::Rect::from_center_size(center, vec2(size, size));
    ui.put(rect, Label::new(rt).selectable(false));
}
