//! Reusable egui UI components.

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
mod select;
mod selection;
mod shell;
mod text;
mod theme;
pub(crate) mod tokens;
mod windows;

pub(crate) use buttons::fit_label;
pub use buttons::{
    ActionButtonSpec, BulkAction, ButtonContent, ButtonSize, ButtonSpec, ButtonVariant,
    ComponentButtons,
};
pub use display::{ComponentDisplay, EmptyStateContent, PillState};
pub use icons::{ComponentIcons, UiIcon, paint_named_phosphor_icon, phosphor_icon};
pub use inputs::{ComponentInputs, InputKind, InputWidth, TextInputSpec};
pub use layout::{ComponentLayout, SectionHeader};
pub use media::{ComponentMedia, TextureFit};
pub(crate) use milsymbol::thicken_point_symbol_lines;
pub use milsymbol::{MilSymbolBuilder, MilSymbolDragPayload};
pub use panel_controls::{
    ComponentPanelControls, PANEL_CONTROL_GAP, PANEL_CONTROL_SIZE, PanelControlItem,
};
pub use rows::{ActionRow, ComponentRows, FieldRow};
pub use select::ComponentSelect;
pub use selection::{ChoiceChip, ComponentSelection, Segment, SegmentStyle};
pub use shell::DEFAULT_LANDSCAPE_WIDTH_FRACTION;
pub use shell::{
    DEFAULT_PANEL_W, DEFAULT_RIGHT_MARGIN, PanelResponse, PanelShell, ResponsivePanel,
    ResponsivePanelContext, default_footer_h, default_header_h, default_portrait_height_fraction,
    landscape_panel_width, paint_portrait_handle,
};
pub(crate) use shell::{PanelHeaderSpec, show_panel_header};
pub(crate) use text::paint_contrast_outlined_galley;
pub use theme::UiTheme;
pub use windows::{ComponentWindows, FloatingWindowResult, FloatingWindowSpec};
