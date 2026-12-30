//! Icon components for reusable UI components.

use eframe::egui::{
    Color32, Context, FontDefinitions, FontFamily, Pos2, Rect, RichText, Stroke, StrokeKind,
    TextStyle, TextWrapMode, Ui, WidgetText, vec2,
};
use egui_phosphor_icons::{Icon, icons};

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum UiIcon {
    Settings,
    Close,
    Check,
    Pin,
    MapPin,
    Camera,
    CameraPhoto,
    Image,
    Stack,
    Puzzle,
    Users,
    Bell,
    Radio,
    NetworkWeb,
    Local,
    Rect,
    Line,
    Circle,
    Hexagon,
    Text,
    Shield,
    MilSymbolInfantry,
    Target,
    Cbrn,
    Power,
    Refresh,
    Eye,
    EyeSlash,
    Plus,
    Minus,
    Info,
    Chat,
    Copy,
    Cube,
    Identification,
    UserFocus,
    Trash,
    Alert,
    Map,
    Navigation,
    Compass,
    Crosshair,
    Search,
    Funnel,
    CaretRight,
    CaretDown,
    Clock,
    Star,
    Send,
    QrCode,
    Download,
    Upload,
    Hash,
    Key,
    Share,
    ArrowLeft,
    ArrowUp,
    ArrowDown,
    CloudOff,
    Pencil,
    Move,
    Envelope,
    Crown,
    ShieldCheck,
    WifiHigh,
    UserPlus,
    DotsThree,
    Pulse,
    Pause,
    Play,
    Guide,
    Rotate,
    Resize,
}

impl UiIcon {
    pub fn rich_text(self) -> RichText {
        match self {
            Self::Settings => regular_icon(icons::GEAR_SIX),
            Self::Close => regular_icon(icons::X),
            Self::Check => regular_icon(icons::CHECK),
            Self::Pin | Self::MapPin => regular_icon(icons::MAP_PIN),
            Self::Camera => regular_icon(icons::VIDEO_CAMERA),
            Self::CameraPhoto => regular_icon(icons::CAMERA),
            Self::Image => regular_icon(icons::IMAGE),
            Self::Stack => regular_icon(icons::STACK),
            Self::Puzzle => regular_icon(icons::PUZZLE_PIECE),
            Self::Users => regular_icon(icons::USERS_THREE),
            Self::Bell => regular_icon(icons::BELL),
            Self::Radio => regular_icon(icons::BROADCAST),
            Self::NetworkWeb => regular_icon(icons::GLOBE_HEMISPHERE_EAST),
            Self::Local => regular_icon(icons::HARD_DRIVES),
            Self::Rect => regular_icon(icons::RECTANGLE),
            Self::Line => regular_icon(icons::LINE_SEGMENT),
            Self::Circle => regular_icon(icons::CIRCLE),
            Self::Hexagon => regular_icon(icons::HEXAGON),
            Self::Text => regular_icon(icons::TEXT_T),
            Self::Shield | Self::MilSymbolInfantry => regular_icon(icons::SHIELD),
            Self::Target => regular_icon(icons::TARGET),
            Self::Cbrn => regular_icon(icons::BIOHAZARD),
            Self::Power => regular_icon(icons::POWER),
            Self::Refresh => regular_icon(icons::ARROWS_CLOCKWISE),
            Self::Eye => regular_icon(icons::EYE),
            Self::EyeSlash => regular_icon(icons::EYE_SLASH),
            Self::Plus => regular_icon(icons::PLUS),
            Self::Minus => regular_icon(icons::MINUS),
            Self::Info => regular_icon(icons::INFO),
            Self::Chat => regular_icon(icons::CHAT_CIRCLE_TEXT),
            Self::Copy => regular_icon(icons::COPY),
            Self::Cube => regular_icon(icons::CUBE),
            Self::Identification => regular_icon(icons::IDENTIFICATION_CARD),
            Self::UserFocus => regular_icon(icons::USER_FOCUS),
            Self::Trash => regular_icon(icons::TRASH),
            Self::Alert => regular_icon(icons::WARNING),
            Self::Map => regular_icon(icons::MAP_TRIFOLD),
            Self::Navigation => regular_icon(icons::NAVIGATION_ARROW),
            Self::Compass => regular_icon(icons::COMPASS),
            Self::Crosshair => regular_icon(icons::CROSSHAIR),
            Self::Search => regular_icon(icons::MAGNIFYING_GLASS),
            Self::Funnel => regular_icon(icons::FUNNEL),
            Self::CaretRight => regular_icon(icons::CARET_RIGHT),
            Self::CaretDown => regular_icon(icons::CARET_DOWN),
            Self::Clock => regular_icon(icons::CLOCK),
            Self::Star => regular_icon(icons::STAR),
            Self::Send => regular_icon(icons::PAPER_PLANE_TILT),
            Self::QrCode => regular_icon(icons::QR_CODE),
            Self::Download => regular_icon(icons::DOWNLOAD_SIMPLE),
            Self::Upload => regular_icon(icons::UPLOAD_SIMPLE),
            Self::Hash => regular_icon(icons::HASH),
            Self::Key => regular_icon(icons::KEY),
            Self::Share => regular_icon(icons::SHARE_NETWORK),
            Self::ArrowLeft => regular_icon(icons::ARROW_LEFT),
            Self::ArrowUp => regular_icon(icons::ARROW_UP),
            Self::ArrowDown => regular_icon(icons::ARROW_DOWN),
            Self::CloudOff => regular_icon(icons::CLOUD_SLASH),
            Self::Pencil => regular_icon(icons::PENCIL_SIMPLE),
            Self::Move => regular_icon(icons::ARROWS_OUT_CARDINAL),
            Self::Envelope => regular_icon(icons::ENVELOPE),
            Self::Crown => regular_icon(icons::CROWN),
            Self::ShieldCheck => regular_icon(icons::SHIELD_CHECK),
            Self::WifiHigh => regular_icon(icons::WIFI_HIGH),
            Self::UserPlus => regular_icon(icons::USER_PLUS),
            Self::DotsThree => regular_icon(icons::DOTS_THREE),
            Self::Pulse => regular_icon(icons::PULSE),
            Self::Pause => regular_icon(icons::PAUSE),
            Self::Play => regular_icon(icons::PLAY),
            Self::Guide => regular_icon(icons::BOOK_OPEN_TEXT),
            Self::Rotate => regular_icon(icons::ARROW_CLOCKWISE),
            Self::Resize => regular_icon(icons::ARROWS_OUT),
        }
    }
}

pub struct ComponentIcons;

impl ComponentIcons {
    pub fn install_fonts(ctx: &Context) {
        let mut fonts = FontDefinitions::default();
        let text_fallbacks = fonts
            .families
            .get(&FontFamily::Proportional)
            .cloned()
            .unwrap_or_default();
        fonts.font_data.insert(
            "phosphor-regular".into(),
            std::sync::Arc::new(eframe::egui::FontData::from_static(include_bytes!(
                "../../../../felrax-core/assets/fonts/Phosphor.ttf"
            ))),
        );
        fonts.families.insert(
            FontFamily::Name("phosphor-regular".into()),
            vec!["phosphor-regular".into()],
        );
        for (family, font_names) in &mut fonts.families {
            let FontFamily::Name(name) = family else {
                continue;
            };
            if !name.starts_with("phosphor-") {
                continue;
            }
            for fallback in &text_fallbacks {
                if !font_names.contains(fallback) {
                    font_names.push(fallback.clone());
                }
            }
        }
        ctx.set_fonts(fonts);
    }

    pub fn paint(ui: &mut Ui, center: Pos2, icon: UiIcon, color: Color32, size: f32) {
        phosphor_icon(ui, center, icon, color, size);
    }
}

pub fn phosphor_icon(ui: &mut Ui, center: Pos2, icon: UiIcon, color: Color32, size: f32) {
    if icon == UiIcon::MilSymbolInfantry {
        let frame = Rect::from_center_size(center, vec2(size * 1.3, size * 0.82));
        let stroke = Stroke::new((size * 0.1).clamp(1.25, 1.8), color);
        ui.painter()
            .rect_stroke(frame, 1.0, stroke, StrokeKind::Inside);
        ui.painter()
            .line_segment([frame.left_top(), frame.right_bottom()], stroke);
        ui.painter()
            .line_segment([frame.right_top(), frame.left_bottom()], stroke);
        return;
    }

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

pub fn paint_named_phosphor_icon(ui: &mut Ui, center: Pos2, name: &str, color: Color32, size: f32) {
    let Some(icon) = Icon::from_name(name) else {
        return;
    };
    let text = WidgetText::from(regular_icon(icon).color(color).size(size));
    let galley = text.into_galley(
        ui,
        Some(TextWrapMode::Extend),
        f32::INFINITY,
        TextStyle::Button,
    );
    ui.painter()
        .galley(center - galley.size() * 0.5, galley, color);
}

fn regular_icon(icon: Icon) -> RichText {
    RichText::new(icon.0).family(FontFamily::Name("phosphor-regular".into()))
}
