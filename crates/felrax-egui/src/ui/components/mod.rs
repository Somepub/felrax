// Allow unused and dead code because some might be a feature and not currently used
#![allow(unused)]

mod buttons;
mod display;
mod icons;
mod inputs;
mod layout;
mod media;
mod milsymbol;
mod navigation;
mod radial_menu;
mod rows;
mod shell;
mod theme;
pub(crate) mod tokens;
mod windows;

pub use buttons::{ButtonContent, ButtonVariant, ComponentButtons};
pub use display::{ComponentDisplay, EmptyStateContent, PillState};
pub use icons::{ComponentIcons, UiIcon, phosphor_icon};
pub use inputs::{ComponentInputs, InputKind, InputWidth, TextInputSpec};
pub use layout::{ComponentLayout, SectionHeader};
pub use media::{ComponentMedia, TextureFit};
pub use milsymbol::{MilSymbolBuilder, MilSymbolDragPayload};
pub use navigation::{ComponentNavigation, NavRailItem};
pub use radial_menu::{
    ChoiceChip, ComponentSelection, RadialAction, RadialItem, RadialMenu, RadialMenuResult,
    RadialMenuStyle, RadialTarget, Segment, SegmentStyle, marker_radial_items,
};
pub use rows::{ActionRow, ComponentRows, FieldRow};
#[cfg(any(target_os = "android", feature = "android-preview"))]
pub use shell::DEFAULT_LANDSCAPE_WIDTH_FRACTION;
pub use shell::{
    DEFAULT_FOOTER_H, DEFAULT_HEADER_H, DEFAULT_PANEL_W, DEFAULT_PORTRAIT_HEIGHT_FRACTION,
    DEFAULT_RIGHT_MARGIN, PanelResponse, PanelShell, ResponsivePanel, ResponsivePanelContext,
    paint_portrait_handle,
};
pub use theme::UiTheme;
pub use windows::{ComponentWindows, FloatingWindowResult, FloatingWindowSpec};
