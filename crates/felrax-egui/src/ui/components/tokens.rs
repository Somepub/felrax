//! UI design tokens for reusable UI components.

use eframe::egui::Color32;
use felrax_core::ui_profile;

pub(crate) const R8: f32 = 8.0;
pub(crate) const R10: f32 = 10.0;
pub(crate) const R7: f32 = 7.0;
pub(crate) const R4: f32 = 4.0;
pub(crate) const R6: f32 = 6.0;
pub(crate) const R12: f32 = 12.0;
pub(crate) const R11: f32 = 11.0;
pub(crate) const R14: f32 = 14.0;
pub(crate) const R5: f32 = 5.0;

pub(crate) const S4: f32 = 4.0;
pub(crate) const S6: f32 = 6.0;
pub(crate) const S8: f32 = 8.0;
pub(crate) const S10: f32 = 10.0;
pub(crate) const S11: f32 = 11.0;
pub(crate) const S12: f32 = 12.0;
pub(crate) const S14: f32 = 14.0;
pub(crate) const S16: f32 = 16.0;
pub(crate) const S18: f32 = 18.0;
pub(crate) const S20: f32 = 20.0;
pub(crate) const S22: f32 = 22.0;
pub(crate) const S28: f32 = 28.0;
pub(crate) const S30: f32 = 30.0;
pub(crate) const S40: f32 = 40.0;
pub(crate) const S48: f32 = 48.0;
pub(crate) const S56: f32 = 56.0;
pub(crate) const S62: f32 = 62.0;
pub(crate) const S76: f32 = 76.0;

pub(crate) const ICON_BTN: f32 = 42.0;
pub(crate) const ICON_BOX: f32 = 34.0;
pub(crate) const ICON_CHIP: f32 = 20.0;
pub(crate) const CHIP_ICON: f32 = 14.0;
pub(crate) const NAV_ICON: f32 = 18.0;
pub(crate) const BTN_ICON: f32 = 13.0;
pub(crate) const SECTION_ICON: f32 = 15.0;

pub(crate) const ROW_H: f32 = 38.0;
pub(crate) const CHIP_H: f32 = 38.0;
pub(crate) const INPUT_H: f32 = 38.0;
pub(crate) const SEGMENT_H: f32 = 36.0;
pub(crate) const BUTTON_H: f32 = 36.0;
pub(crate) const TOOLBAR_H: f32 = 40.0;

pub(crate) const FS: f32 = 12.0;
pub(crate) const FM: f32 = 14.0;
pub(crate) const FL: f32 = 16.0;
pub(crate) const FMONO: f32 = 10.0;
pub(crate) const FMS: f32 = 12.5;
pub(crate) const FHEADER: f32 = 15.0;
pub(crate) const F8: f32 = 8.0;
pub(crate) const F9: f32 = 9.0;
pub(crate) const F10: f32 = 10.0;
pub(crate) const F11: f32 = 11.0;
pub(crate) const F13: f32 = 13.0;
pub(crate) const HEADER_ICON: f32 = 15.0;
pub(crate) const SHIELD_ICON: f32 = 15.0;
pub(crate) const S36: f32 = 36.0;
pub(crate) const FXL: f32 = 18.0;
pub(crate) const SW: f32 = 1.0;
pub(crate) const S2: f32 = 2.0;

pub(crate) const BUTTON_H_COMPACT: f32 = 28.0;
pub(crate) fn button_h_tiny() -> f32 {
    if ui_profile::compact_ui() { 20.0 } else { 24.0 }
}
pub(crate) const BUTTON_H_REGULAR: f32 = 34.0;
pub(crate) const BUTTON_H_LARGE: f32 = 40.0;
pub(crate) const FPS_WIDTH_COMPACT: f32 = 180.0;
pub(crate) const FPS_WIDTH: f32 = 236.0;
pub(crate) const FPS_FONT_COMPACT: f32 = F9;
pub(crate) const FPS_PADDING_COMPACT: i8 = 5;
pub(crate) const FPS_PADDING: i8 = 8;
pub(crate) const FPS_RADIUS_COMPACT: u8 = 7;
pub(crate) const FPS_RADIUS: u8 = 10;

pub(crate) const MAP_SELECTION_HALO_W: f32 = 5.0;
pub(crate) const MAP_SELECTION_STROKE_W: f32 = 2.0;
pub(crate) const MAP_POINT_SELECTION_HALO_W: f32 = 6.0;
pub(crate) const MAP_POINT_SELECTION_STROKE_W: f32 = 2.5;
pub(crate) const MAP_PLACEMENT_DOT_RADIUS: f32 = 3.5;
pub(crate) const MAP_PLACEMENT_RING_RADIUS: f32 = 5.0;
pub(crate) const MAP_RADIAL_DOT_RADIUS: f32 = 4.0;
pub(crate) const MAP_RADIAL_RING_RADIUS: f32 = 6.0;
pub(crate) const MAP_RADIAL_RING_W: f32 = 1.5;
pub(crate) const MAP_PREVIEW_ALPHA: u8 = 125;

pub(crate) const MAP_CHOOSER_MIN_W: f32 = 260.0;
pub(crate) const MAP_CHOOSER_MAX_W: f32 = 390.0;
pub(crate) const MAP_CHOOSER_HEADER_H: f32 = 61.0;
pub(crate) const MAP_CHOOSER_ROW_H: f32 = 64.0;
pub(crate) const MAP_CHOOSER_ADD_ROW_H: f32 = 56.0;
pub(crate) const MAP_CHOOSER_PREVIEW_SIZE: f32 = 42.0;
pub(crate) const MAP_CHOOSER_PREVIEW_BORDER_W: f32 = 1.5;
pub(crate) const MAP_CHOOSER_BADGE_SIZE: (f32, f32) = (38.0, 17.0);

pub(crate) const AVATAR_PALETTES: [(Color32, Color32, Color32); 3] = [
    (
        Color32::from_rgba_premultiplied(46, 36, 20, 50),
        Color32::from_rgb(235, 184, 100),
        Color32::from_rgba_premultiplied(55, 43, 24, 60),
    ),
    (
        Color32::from_rgba_premultiplied(11, 37, 49, 50),
        Color32::from_rgb(56, 189, 248),
        Color32::from_rgba_premultiplied(13, 44, 58, 60),
    ),
    (
        Color32::from_rgba_premultiplied(49, 37, 7, 50),
        Color32::from_rgb(251, 191, 36),
        Color32::from_rgba_premultiplied(59, 45, 8, 60),
    ),
];
