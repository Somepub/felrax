//! Reusable interactive UI widgets.

mod add_map_radial;
mod chat;
mod confirmation;
pub mod favorites;
mod fps_counter;
mod group_send;
pub(crate) use group_send::resolve_room;
mod info;
mod loading;
mod map_controls;
mod menu_toolbar;
mod moving_object;
mod radial_menu;
mod scale_bar;

#[cfg(feature = "milgraphics")]
mod milgraphic_placement;

pub use add_map_radial::{AddMapAction, AddMapDrawing, AddObjectRadialChoice, AddObjectRadialMenu};
pub use chat::Chat;
pub use confirmation::{Confirmation, ConfirmationResult};
pub use favorites::{FavoritesWidget, FavoritesWidgetResult};
pub use fps_counter::FpsCounter;
pub(crate) use fps_counter::FrameMeasurements;
pub use group_send::GroupSendWidget;
pub use info::Info;
pub(crate) use info::MapCredit;
pub use loading::LoadingIndicator;
pub use map_controls::MapControls;
pub(crate) use map_controls::{MapControlAction, MapControlSnapshot};
pub use menu_toolbar::MenuToolbar;
pub use moving_object::MovingObjectIndicator;
pub use radial_menu::{RadialAction, RadialTarget, SelectObjectRadialMenu, marker_radial_items};
pub use scale_bar::ScaleBar;
pub(crate) use scale_bar::ScaleBarSnapshot;

#[cfg(feature = "milgraphics")]
pub use milgraphic_placement::{
    MilGraphicEditAction, MilGraphicEditPanel, MilGraphicPlacementAction,
    MilGraphicPlacementIndicator,
};
