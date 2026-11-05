use eframe::egui::{
    Color32, Context, FontDefinitions, FontFamily, Pos2, Rect, RichText, Stroke, StrokeKind,
    TextStyle, TextWrapMode, Ui, WidgetText, vec2,
};
use egui_phosphor_icons::{Icon, add_fonts, icons};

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
}

impl UiIcon {
    pub fn rich_text(self) -> RichText {
        match self {
            Self::Settings => icons::GEAR_SIX.regular(),
            Self::Close => icons::X.regular(),
            Self::Check => icons::CHECK.regular(),
            Self::Pin | Self::MapPin => icons::MAP_PIN.regular(),
            Self::Camera => icons::VIDEO_CAMERA.regular(),
            Self::CameraPhoto => icons::CAMERA.regular(),
            Self::Image => icons::IMAGE.regular(),
            Self::Stack => icons::STACK.regular(),
            Self::Puzzle => icons::PUZZLE_PIECE.regular(),
            Self::Users => icons::USERS_THREE.regular(),
            Self::Bell => icons::BELL.regular(),
            Self::Radio => icons::BROADCAST.regular(),
            Self::NetworkWeb => icons::GLOBE_HEMISPHERE_EAST.regular(),
            Self::Local => icons::HARD_DRIVES.regular(),
            Self::Rect => icons::RECTANGLE.regular(),
            Self::Line => icons::LINE_SEGMENT.regular(),
            Self::Circle => icons::CIRCLE.regular(),
            Self::Hexagon => icons::HEXAGON.regular(),
            Self::Text => icons::TEXT_T.regular(),
            Self::Shield | Self::MilSymbolInfantry => icons::SHIELD.regular(),
            Self::Target => icons::TARGET.regular(),
            Self::Cbrn => icons::BIOHAZARD.regular(),
            Self::Power => icons::POWER.regular(),
            Self::Refresh => icons::ARROWS_CLOCKWISE.regular(),
            Self::Eye => icons::EYE.regular(),
            Self::EyeSlash => icons::EYE_SLASH.regular(),
            Self::Plus => icons::PLUS.regular(),
            Self::Minus => icons::MINUS.regular(),
            Self::Info => icons::INFO.regular(),
            Self::Chat => icons::CHAT_CIRCLE_TEXT.regular(),
            Self::Copy => icons::COPY.regular(),
            Self::Cube => icons::CUBE.regular(),
            Self::Identification => icons::IDENTIFICATION_CARD.regular(),
            Self::UserFocus => icons::USER_FOCUS.regular(),
            Self::Trash => icons::TRASH.regular(),
            Self::Alert => icons::WARNING.regular(),
            Self::Map => icons::MAP_TRIFOLD.regular(),
            Self::Navigation => icons::NAVIGATION_ARROW.regular(),
            Self::Compass => icons::COMPASS.regular(),
            Self::Crosshair => icons::CROSSHAIR.regular(),
            Self::Search => icons::MAGNIFYING_GLASS.regular(),
            Self::Funnel => icons::FUNNEL.regular(),
            Self::CaretRight => icons::CARET_RIGHT.regular(),
            Self::CaretDown => icons::CARET_DOWN.regular(),
            Self::Clock => icons::CLOCK.regular(),
            Self::Star => icons::STAR.regular(),
            Self::Send => icons::PAPER_PLANE_TILT.regular(),
            Self::QrCode => icons::QR_CODE.regular(),
            Self::Download => icons::DOWNLOAD_SIMPLE.regular(),
            Self::Upload => icons::UPLOAD_SIMPLE.regular(),
            Self::Hash => icons::HASH.regular(),
            Self::Key => icons::KEY.regular(),
            Self::Share => icons::SHARE_NETWORK.regular(),
            Self::ArrowLeft => icons::ARROW_LEFT.regular(),
            Self::ArrowUp => icons::ARROW_UP.regular(),
            Self::ArrowDown => icons::ARROW_DOWN.regular(),
            Self::CloudOff => icons::CLOUD_SLASH.regular(),
            Self::Pencil => icons::PENCIL_SIMPLE.regular(),
            Self::Move => icons::ARROWS_OUT_CARDINAL.regular(),
            Self::Envelope => icons::ENVELOPE.regular(),
            Self::Crown => icons::CROWN.regular(),
            Self::ShieldCheck => icons::SHIELD_CHECK.regular(),
            Self::WifiHigh => icons::WIFI_HIGH.regular(),
            Self::UserPlus => icons::USER_PLUS.regular(),
            Self::DotsThree => icons::DOTS_THREE.regular(),
            Self::Pulse => icons::PULSE.regular(),
            Self::Pause => icons::PAUSE.regular(),
            Self::Play => icons::PLAY.regular(),
            Self::Guide => icons::BOOK_OPEN_TEXT.regular(),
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
        add_fonts(&mut fonts);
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
    let text = WidgetText::from(icon.regular().color(color).size(size));
    let galley = text.into_galley(
        ui,
        Some(TextWrapMode::Extend),
        f32::INFINITY,
        TextStyle::Button,
    );
    ui.painter()
        .galley(center - galley.size() * 0.5, galley, color);
}
