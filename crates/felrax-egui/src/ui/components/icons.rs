use eframe::egui::{
    Color32, Context, FontDefinitions, Pos2, RichText, TextStyle, TextWrapMode, Ui, WidgetText,
};
use egui_phosphor_icons::{add_fonts, icons};

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum UiIcon {
    Settings,
    Close,
    Check,
    Pin,
    MapPin,
    Camera,
    Stack,
    Puzzle,
    Users,
    Radio,
    NetworkWeb,
    Local,
    Rect,
    Line,
    Circle,
    Text,
    Shield,
    Target,
    Cbrn,
    Power,
    Refresh,
    Eye,
    EyeSlash,
    Plus,
    Info,
    Chat,
    Copy,
    Cube,
    Identification,
    UserFocus,
    Trash,
    Alert,
    Map,
    Compass,
    Crosshair,
}

impl UiIcon {
    pub fn rich_text(self) -> RichText {
        match self {
            Self::Settings => icons::GEAR_SIX.regular(),
            Self::Close => icons::X.regular(),
            Self::Check => icons::CHECK.regular(),
            Self::Pin | Self::MapPin => icons::MAP_PIN.regular(),
            Self::Camera => icons::VIDEO_CAMERA.regular(),
            Self::Stack => icons::STACK.regular(),
            Self::Puzzle => icons::PUZZLE_PIECE.regular(),
            Self::Users => icons::USERS_THREE.regular(),
            Self::Radio => icons::BROADCAST.regular(),
            Self::NetworkWeb => icons::GLOBE_HEMISPHERE_EAST.regular(),
            Self::Local => icons::HARD_DRIVES.regular(),
            Self::Rect => icons::RECTANGLE.regular(),
            Self::Line => icons::LINE_SEGMENT.regular(),
            Self::Circle => icons::CIRCLE.regular(),
            Self::Text => icons::TEXT_T.regular(),
            Self::Shield => icons::SHIELD.regular(),
            Self::Target => icons::TARGET.regular(),
            Self::Cbrn => icons::BIOHAZARD.regular(),
            Self::Power => icons::POWER.regular(),
            Self::Refresh => icons::ARROWS_CLOCKWISE.regular(),
            Self::Eye => icons::EYE.regular(),
            Self::EyeSlash => icons::EYE_SLASH.regular(),
            Self::Plus => icons::PLUS.regular(),
            Self::Info => icons::INFO.regular(),
            Self::Chat => icons::CHAT_CIRCLE_TEXT.regular(),
            Self::Copy => icons::COPY.regular(),
            Self::Cube => icons::CUBE.regular(),
            Self::Identification => icons::IDENTIFICATION_CARD.regular(),
            Self::UserFocus => icons::USER_FOCUS.regular(),
            Self::Trash => icons::TRASH.regular(),
            Self::Alert => icons::WARNING.regular(),
            Self::Map => icons::MAP_TRIFOLD.regular(),
            Self::Compass => icons::COMPASS.regular(),
            Self::Crosshair => icons::CROSSHAIR.regular(),
        }
    }
}

pub struct ComponentIcons;

impl ComponentIcons {
    pub fn install_fonts(ctx: &Context) {
        let mut fonts = FontDefinitions::default();
        add_fonts(&mut fonts);
        ctx.set_fonts(fonts);
    }

    pub fn paint(ui: &mut Ui, center: Pos2, icon: UiIcon, color: Color32, size: f32) {
        phosphor_icon(ui, center, icon, color, size);
    }
}

pub fn phosphor_icon(ui: &mut Ui, center: Pos2, icon: UiIcon, color: Color32, size: f32) {
    let text = WidgetText::from(icon.rich_text().color(color).size(size));

    let galley = text.into_galley(
        ui,
        Some(TextWrapMode::Extend),
        f32::INFINITY,
        TextStyle::Button,
    );

    let pos = center - galley.size() * 0.5;

    ui.painter().galley(pos, galley, color);
}
