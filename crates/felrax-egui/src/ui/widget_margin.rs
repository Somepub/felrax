//! Map widget spacing around panels and screen edges.

use eframe::egui::Context;
use felrax_core::ui_profile;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MapWidget {
    Info,
    Loading,
    Scale,
    Favorites,
    MenuToolbar,
    MovingIndicator,
    #[cfg(feature = "milgraphics")]
    PlacementIndicator,
    MapControls,
    FpsCounter,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MapWidgetLayout {
    Desktop,
    AndroidPortrait,
    AndroidLandscape,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct MapWidgetMargins {
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
    pub left: f32,
    pub portrait_panel_gap: f32,
    pub landscape_panel_gap: f32,
}

impl MapWidget {
    pub fn margins(self, ctx: &Context) -> MapWidgetMargins {
        margins(self, MapWidgetLayout::current(ctx))
    }
}

impl MapWidgetLayout {
    pub fn current(ctx: &Context) -> Self {
        if ui_profile::compact_ui() {
            let content = ctx.content_rect();
            if content.height() > content.width() {
                Self::AndroidPortrait
            } else {
                Self::AndroidLandscape
            }
        } else {
            Self::Desktop
        }
    }
}

const DESKTOP_INFO: MapWidgetMargins = MapWidgetMargins {
    top: 0.0,
    right: 12.0,
    bottom: 18.0,
    left: 0.0,
    portrait_panel_gap: 3.0,
    landscape_panel_gap: 10.0,
};

const DESKTOP_SCALE: MapWidgetMargins = MapWidgetMargins {
    top: 0.0,
    right: 0.0,
    bottom: 18.0,
    left: 12.0,
    portrait_panel_gap: 3.0,
    landscape_panel_gap: 0.0,
};

const DESKTOP_LOADING: MapWidgetMargins = MapWidgetMargins {
    top: 78.0,
    right: 0.0,
    bottom: 0.0,
    left: 65.0,
    portrait_panel_gap: 0.0,
    landscape_panel_gap: 0.0,
};

const DESKTOP_FAVORITES: MapWidgetMargins = MapWidgetMargins {
    top: 78.0,
    right: 0.0,
    bottom: 0.0,
    left: 0.0,
    portrait_panel_gap: 0.0,
    landscape_panel_gap: 12.0,
};

const DESKTOP_MENU_TOOLBAR: MapWidgetMargins = MapWidgetMargins {
    top: 16.0,
    right: 0.0,
    bottom: 0.0,
    left: 12.0,
    portrait_panel_gap: 0.0,
    landscape_panel_gap: 0.0,
};

const DESKTOP_MOVING_INDICATOR: MapWidgetMargins = MapWidgetMargins {
    top: 6.0,
    right: 0.0,
    bottom: 0.0,
    left: 42.0,
    portrait_panel_gap: 0.0,
    landscape_panel_gap: 0.0,
};

#[cfg(feature = "milgraphics")]
const DESKTOP_PLACEMENT_INDICATOR: MapWidgetMargins = DESKTOP_MOVING_INDICATOR;

const DESKTOP_FPS: MapWidgetMargins = MapWidgetMargins {
    top: 4.0,
    right: 8.0,
    bottom: 0.0,
    left: 0.0,
    portrait_panel_gap: 0.0,
    landscape_panel_gap: 0.0,
};

const DESKTOP_MAP_CONTROLS: MapWidgetMargins = MapWidgetMargins {
    top: 86.0,
    right: 0.0,
    bottom: 0.0,
    left: 12.0,
    portrait_panel_gap: 0.0,
    landscape_panel_gap: 0.0,
};

const ANDROID_PORTRAIT_INFO: MapWidgetMargins = MapWidgetMargins {
    top: 0.0,
    right: 4.0,
    bottom: 5.0,
    left: 0.0,
    portrait_panel_gap: 18.0,
    landscape_panel_gap: 4.0,
};

const ANDROID_LANDSCAPE_INFO: MapWidgetMargins = MapWidgetMargins {
    top: 0.0,
    right: 4.0,
    bottom: 5.0,
    left: 0.0,
    portrait_panel_gap: 18.0,
    landscape_panel_gap: 4.0,
};

const ANDROID_PORTRAIT_SCALE: MapWidgetMargins = MapWidgetMargins {
    top: 0.0,
    right: 0.0,
    bottom: 5.0,
    left: 8.0,
    portrait_panel_gap: 18.0,
    landscape_panel_gap: 0.0,
};

const ANDROID_LANDSCAPE_SCALE: MapWidgetMargins = MapWidgetMargins {
    left: 12.0,
    ..ANDROID_PORTRAIT_SCALE
};

const ANDROID_PORTRAIT_LOADING: MapWidgetMargins = MapWidgetMargins {
    top: 66.0,
    right: 0.0,
    bottom: 0.0,
    left: 65.0,
    portrait_panel_gap: 0.0,
    landscape_panel_gap: 0.0,
};

const ANDROID_LANDSCAPE_LOADING: MapWidgetMargins = MapWidgetMargins {
    top: 66.0,
    right: 0.0,
    bottom: 0.0,
    left: 65.0,
    portrait_panel_gap: 0.0,
    landscape_panel_gap: 0.0,
};

const ANDROID_PORTRAIT_FAVORITES: MapWidgetMargins = MapWidgetMargins {
    top: 70.0,
    right: 0.0,
    bottom: 0.0,
    left: 0.0,
    portrait_panel_gap: 0.0,
    landscape_panel_gap: 0.0,
};

const ANDROID_LANDSCAPE_FAVORITES: MapWidgetMargins = MapWidgetMargins {
    top: 70.0,
    right: 0.0,
    bottom: 0.0,
    left: 0.0,
    portrait_panel_gap: 0.0,
    landscape_panel_gap: 0.0,
};

const ANDROID_PORTRAIT_MENU_TOOLBAR: MapWidgetMargins = MapWidgetMargins {
    top: 16.0,
    right: 0.0,
    bottom: 0.0,
    left: 12.0,
    portrait_panel_gap: 0.0,
    landscape_panel_gap: 0.0,
};

const ANDROID_PORTRAIT_MOVING_INDICATOR: MapWidgetMargins = MapWidgetMargins {
    top: 6.0,
    right: 0.0,
    bottom: 0.0,
    left: 40.0,
    portrait_panel_gap: 0.0,
    landscape_panel_gap: 0.0,
};

#[cfg(feature = "milgraphics")]
const ANDROID_PORTRAIT_PLACEMENT_INDICATOR: MapWidgetMargins = ANDROID_PORTRAIT_MOVING_INDICATOR;

const ANDROID_LANDSCAPE_MENU_TOOLBAR: MapWidgetMargins = MapWidgetMargins {
    top: 16.0,
    right: 0.0,
    bottom: 0.0,
    left: 12.0,
    portrait_panel_gap: 0.0,
    landscape_panel_gap: 0.0,
};

const ANDROID_LANDSCAPE_MOVING_INDICATOR: MapWidgetMargins = MapWidgetMargins {
    top: 6.0,
    right: 0.0,
    bottom: 0.0,
    left: 40.0,
    portrait_panel_gap: 0.0,
    landscape_panel_gap: 0.0,
};

#[cfg(feature = "milgraphics")]
const ANDROID_LANDSCAPE_PLACEMENT_INDICATOR: MapWidgetMargins = ANDROID_LANDSCAPE_MOVING_INDICATOR;

const ANDROID_PORTRAIT_MAP_CONTROLS: MapWidgetMargins = MapWidgetMargins {
    top: 70.0,
    right: 0.0,
    bottom: 0.0,
    left: 12.0,
    portrait_panel_gap: 0.0,
    landscape_panel_gap: 0.0,
};

const ANDROID_LANDSCAPE_MAP_CONTROLS: MapWidgetMargins = MapWidgetMargins {
    top: 70.0,
    right: 0.0,
    bottom: 0.0,
    left: 12.0,
    portrait_panel_gap: 0.0,
    landscape_panel_gap: 0.0,
};

const ANDROID_PORTRAIT_FPS: MapWidgetMargins = MapWidgetMargins {
    top: 66.0,
    right: 4.0,
    bottom: 0.0,
    left: 0.0,
    portrait_panel_gap: 0.0,
    landscape_panel_gap: 0.0,
};

const ANDROID_LANDSCAPE_FPS: MapWidgetMargins = MapWidgetMargins {
    top: 4.0,
    right: 4.0,
    bottom: 0.0,
    left: 0.0,
    portrait_panel_gap: 0.0,
    landscape_panel_gap: 0.0,
};

const fn margins(widget: MapWidget, layout: MapWidgetLayout) -> MapWidgetMargins {
    match (layout, widget) {
        (MapWidgetLayout::Desktop, MapWidget::Info) => DESKTOP_INFO,
        (MapWidgetLayout::Desktop, MapWidget::Loading) => DESKTOP_LOADING,
        (MapWidgetLayout::Desktop, MapWidget::Scale) => DESKTOP_SCALE,
        (MapWidgetLayout::Desktop, MapWidget::Favorites) => DESKTOP_FAVORITES,
        (MapWidgetLayout::Desktop, MapWidget::MenuToolbar) => DESKTOP_MENU_TOOLBAR,
        (MapWidgetLayout::Desktop, MapWidget::MovingIndicator) => DESKTOP_MOVING_INDICATOR,
        #[cfg(feature = "milgraphics")]
        (MapWidgetLayout::Desktop, MapWidget::PlacementIndicator) => DESKTOP_PLACEMENT_INDICATOR,
        (MapWidgetLayout::Desktop, MapWidget::MapControls) => DESKTOP_MAP_CONTROLS,
        (MapWidgetLayout::Desktop, MapWidget::FpsCounter) => DESKTOP_FPS,
        (MapWidgetLayout::AndroidPortrait, MapWidget::Info) => ANDROID_PORTRAIT_INFO,
        (MapWidgetLayout::AndroidPortrait, MapWidget::Loading) => ANDROID_PORTRAIT_LOADING,
        (MapWidgetLayout::AndroidPortrait, MapWidget::Scale) => ANDROID_PORTRAIT_SCALE,
        (MapWidgetLayout::AndroidPortrait, MapWidget::Favorites) => ANDROID_PORTRAIT_FAVORITES,
        (MapWidgetLayout::AndroidPortrait, MapWidget::MenuToolbar) => ANDROID_PORTRAIT_MENU_TOOLBAR,
        (MapWidgetLayout::AndroidPortrait, MapWidget::MovingIndicator) => {
            ANDROID_PORTRAIT_MOVING_INDICATOR
        }
        #[cfg(feature = "milgraphics")]
        (MapWidgetLayout::AndroidPortrait, MapWidget::PlacementIndicator) => {
            ANDROID_PORTRAIT_PLACEMENT_INDICATOR
        }
        (MapWidgetLayout::AndroidPortrait, MapWidget::MapControls) => ANDROID_PORTRAIT_MAP_CONTROLS,
        (MapWidgetLayout::AndroidLandscape, MapWidget::Info) => ANDROID_LANDSCAPE_INFO,
        (MapWidgetLayout::AndroidLandscape, MapWidget::Loading) => ANDROID_LANDSCAPE_LOADING,
        (MapWidgetLayout::AndroidLandscape, MapWidget::Scale) => ANDROID_LANDSCAPE_SCALE,
        (MapWidgetLayout::AndroidLandscape, MapWidget::Favorites) => ANDROID_LANDSCAPE_FAVORITES,
        (MapWidgetLayout::AndroidLandscape, MapWidget::MenuToolbar) => {
            ANDROID_LANDSCAPE_MENU_TOOLBAR
        }
        (MapWidgetLayout::AndroidLandscape, MapWidget::MovingIndicator) => {
            ANDROID_LANDSCAPE_MOVING_INDICATOR
        }
        #[cfg(feature = "milgraphics")]
        (MapWidgetLayout::AndroidLandscape, MapWidget::PlacementIndicator) => {
            ANDROID_LANDSCAPE_PLACEMENT_INDICATOR
        }
        (MapWidgetLayout::AndroidLandscape, MapWidget::MapControls) => {
            ANDROID_LANDSCAPE_MAP_CONTROLS
        }
        (MapWidgetLayout::AndroidPortrait, MapWidget::FpsCounter) => ANDROID_PORTRAIT_FPS,
        (MapWidgetLayout::AndroidLandscape, MapWidget::FpsCounter) => ANDROID_LANDSCAPE_FPS,
    }
}
