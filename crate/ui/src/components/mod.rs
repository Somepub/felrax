mod drawing_indicator;
mod feature_selection_popup;
mod info;
mod menu_icons;
mod tile_switch;

pub use drawing_indicator::DrawingIndicator;
pub use feature_selection_popup::FeatureSelectionPopup;
pub use info::Info;
pub use menu_icons::MenuIcons;
pub use tile_switch::TileSwitch;

pub fn get_top_margin() -> f32 {
    #[cfg(target_os = "android")]
    {
        48.0
    }
    #[cfg(not(target_os = "android"))]
    {
        16.0
    }
}
