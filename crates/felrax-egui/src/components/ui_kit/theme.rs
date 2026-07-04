use eframe::egui::Color32;

#[derive(Clone, Copy, Debug)]
pub struct UiTheme {
    pub bg: Color32,
    pub header: Color32,
    pub card: Color32,
    pub card_hover: Color32,
    pub card_active: Color32,
    pub input: Color32,
    pub input_hover: Color32,
    pub border: Color32,
    pub border_active: Color32,
    pub border_soft: Color32,
    pub text: Color32,
    pub text_muted: Color32,
    pub section: Color32,
    pub primary: Color32,
    pub primary_hover: Color32,
    pub primary_soft: Color32,
    pub primary_text: Color32,
    pub secondary: Color32,
    pub secondary_hover: Color32,
    pub danger: Color32,
    pub danger_bg: Color32,
    pub danger_bg_hover: Color32,
    pub danger_border: Color32,
}

impl UiTheme {
    pub fn tactical_dark() -> Self {
        Self {
            bg: Color32::from_rgb(18, 18, 18),
            header: Color32::from_rgb(18, 18, 18),
            card: Color32::from_rgb(23, 23, 23),
            card_hover: Color32::from_rgb(30, 30, 30),
            card_active: Color32::from_rgb(34, 34, 34),
            input: Color32::from_rgb(64, 64, 64),
            input_hover: Color32::from_rgb(75, 75, 75),
            border: Color32::from_rgb(54, 54, 54),
            border_active: Color32::from_rgb(100, 100, 100),
            border_soft: Color32::from_rgba_premultiplied(255, 255, 255, 18),
            text: Color32::from_rgb(245, 245, 245),
            text_muted: Color32::from_rgb(161, 161, 170),
            section: Color32::from_rgb(176, 190, 204),
            primary: Color32::from_rgb(235, 236, 238),
            primary_hover: Color32::from_rgb(250, 250, 252),
            primary_soft: Color32::from_rgb(43, 45, 51),
            primary_text: Color32::from_rgb(18, 18, 18),
            secondary: Color32::from_rgb(34, 34, 34),
            secondary_hover: Color32::from_rgb(43, 43, 43),
            danger: Color32::from_rgb(255, 132, 140),
            danger_bg: Color32::from_rgb(58, 21, 27),
            danger_bg_hover: Color32::from_rgb(72, 28, 34),
            danger_border: Color32::from_rgb(140, 56, 64),
        }
    }
}
