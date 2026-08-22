// Allow unused and dead code because some might be a feature and not currently used
#![allow(unused)]

mod buttons;
mod display;
mod icons;
mod inputs;
mod layout;
mod media;
mod milsymbol;
mod panel_controls;
mod rows;
mod selection;
mod shell;
mod theme;
pub(crate) mod tokens;
mod windows;

pub use buttons::{BulkAction, ButtonContent, ButtonSize, ButtonVariant, ComponentButtons};
pub use display::{ComponentDisplay, EmptyStateContent, PillState};
pub use icons::{ComponentIcons, UiIcon, paint_named_phosphor_icon, phosphor_icon};
pub use inputs::{ComponentInputs, InputKind, InputWidth, TextInputSpec};
pub use layout::{ComponentLayout, SectionHeader};
pub use media::{ComponentMedia, TextureFit};
pub use milsymbol::{MilSymbolBuilder, MilSymbolDragPayload};
pub use panel_controls::{
    ComponentPanelControls, PANEL_CONTROL_GAP, PANEL_CONTROL_SIZE, PanelControlItem,
};
pub use rows::{ActionRow, ComponentRows, FieldRow};
pub use selection::{ChoiceChip, ComponentSelection, Segment, SegmentStyle};
#[cfg(any(target_os = "android", feature = "android-preview"))]
pub use shell::DEFAULT_LANDSCAPE_WIDTH_FRACTION;
pub use shell::{
    DEFAULT_FOOTER_H, DEFAULT_HEADER_H, DEFAULT_PANEL_W, DEFAULT_PORTRAIT_HEIGHT_FRACTION,
    DEFAULT_RIGHT_MARGIN, PanelResponse, PanelShell, ResponsivePanel, ResponsivePanelContext,
    landscape_panel_width, paint_portrait_handle,
};
pub(crate) use shell::{PanelHeaderSpec, show_panel_header};
pub use theme::UiTheme;
pub use windows::{ComponentWindows, FloatingWindowResult, FloatingWindowSpec};
