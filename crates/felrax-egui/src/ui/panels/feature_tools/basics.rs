use crate::ui::components::tokens::S10;
use crate::ui::components::{UiIcon, UiTheme};
use crate::ui::panels::feature_tools::actions::{FeatureChoiceChip, add_map_drawing};
use crate::ui::panels::feature_tools::points::helpers::{phosphor_icon_action, vehicle_action};
use crate::ui::panels::feature_tools::{FeatureToolsPanel, FeatureType};
use crate::ui::widgets::AddMapAction;
use eframe::egui::Ui;
use felrax_core::map::{DrawMode, MarkerMode};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum BasicTool {
    Point(MarkerMode),
    Drawing(DrawMode),
}

impl BasicTool {
    const ALL: [Self; 12] = [
        Self::Point(MarkerMode::Dot),
        Self::Point(MarkerMode::Text),
        Self::Point(MarkerMode::Image),
        Self::Point(MarkerMode::MilSymbol),
        Self::Point(MarkerMode::PhosphorIcon),
        Self::Point(MarkerMode::VehicleModel),
        Self::Drawing(DrawMode::Rectangle),
        Self::Drawing(DrawMode::Circle),
        Self::Drawing(DrawMode::Ellipse),
        Self::Drawing(DrawMode::Shape),
        Self::Drawing(DrawMode::Line),
        Self::Drawing(DrawMode::Freehand),
    ];

    fn of(tab: FeatureType) -> Vec<Self> {
        Self::ALL
            .into_iter()
            .filter(|tool| tool.tab() == tab)
            .collect()
    }

    #[cfg(any(feature = "milgraphics", test))]
    pub(super) fn matching(query: &str) -> Vec<Self> {
        let query = query.to_lowercase();
        Self::ALL
            .into_iter()
            .filter(|tool| {
                let label = tool.label().to_lowercase();
                query
                    .split_whitespace()
                    .all(|word| label.contains(word) || tool.search_words().contains(word))
            })
            .collect()
    }

    fn tab(self) -> FeatureType {
        match self {
            Self::Point(_) => FeatureType::Symbols,
            Self::Drawing(_) => FeatureType::Drawing,
        }
    }

    #[cfg(any(feature = "milgraphics", test))]
    fn label(self) -> &'static str {
        self.label_and_icon().0
    }

    fn label_and_icon(self) -> (&'static str, UiIcon) {
        match self {
            Self::Point(mode) => match mode {
                MarkerMode::None | MarkerMode::Dot => ("Dot", UiIcon::Circle),
                MarkerMode::Text => ("Text", UiIcon::Text),
                MarkerMode::Image => ("Image", UiIcon::Image),
                MarkerMode::MilSymbol => ("MilSymbol", UiIcon::MilSymbolInfantry),
                MarkerMode::PhosphorIcon => ("Icons", UiIcon::Star),
                MarkerMode::VehicleModel => ("Vehicles", UiIcon::Cube),
            },
            Self::Drawing(mode) => match mode {
                DrawMode::Rectangle => ("Rectangle", UiIcon::Rect),
                DrawMode::Circle => ("Circle", UiIcon::Circle),
                DrawMode::Ellipse => ("Ellipse", UiIcon::Circle),
                DrawMode::Shape => ("Shape", UiIcon::Hexagon),
                DrawMode::Freehand => ("Freehand", UiIcon::Pencil),
                DrawMode::None | DrawMode::Line => ("Line", UiIcon::Line),
            },
        }
    }

    #[cfg(any(feature = "milgraphics", test))]
    fn search_words(self) -> &'static str {
        match self {
            Self::Point(mode) => match mode {
                MarkerMode::None | MarkerMode::Dot => "basic point marker",
                MarkerMode::Text => "basic point label",
                MarkerMode::Image => "basic point photo picture",
                MarkerMode::MilSymbol => "basic point military unit symbol",
                MarkerMode::PhosphorIcon => "basic point marker",
                MarkerMode::VehicleModel => "basic point model aircraft",
            },
            Self::Drawing(mode) => match mode {
                DrawMode::Rectangle => "basic drawing square box",
                DrawMode::Circle => "basic drawing round",
                DrawMode::Ellipse => "basic drawing oval",
                DrawMode::Shape => "basic drawing polygon area",
                DrawMode::Freehand => "basic drawing pencil sketch",
                DrawMode::None | DrawMode::Line => "basic drawing",
            },
        }
    }
}

impl FeatureToolsPanel {
    pub(super) fn basic_section(&mut self, ui: &mut Ui, theme: UiTheme, tab: FeatureType) {
        let tools = BasicTool::of(tab);
        let label = match tab {
            FeatureType::Symbols => "Basic markers",
            FeatureType::Drawing => "Basic drawings",
        };
        let open = !self.closed_basics.contains(&tab);
        if Self::expandable_header(ui, theme, ("basic_tools", tab), label, tools.len(), open) {
            if open {
                self.closed_basics.insert(tab);
            } else {
                self.closed_basics.remove(&tab);
            }
        }
        if !self.closed_basics.contains(&tab) {
            ui.add_space(S10);
            self.basic_grid(ui, theme, &tools);
        }
    }

    pub(super) fn basic_grid(&mut self, ui: &mut Ui, theme: UiTheme, tools: &[BasicTool]) {
        self.tool_grid(ui, tools, |this, ui, tool, width| {
            let (label, icon) = tool.label_and_icon();
            let clicked = this.choice_chip(
                ui,
                FeatureChoiceChip {
                    width,
                    label,
                    icon,
                    active: this.is_basic_active(tool),
                    theme,
                    drag_action: this.basic_action(tool),
                },
            );
            if clicked {
                this.select_basic(tool);
            }
        });
    }

    fn is_basic_active(&self, tool: BasicTool) -> bool {
        match tool {
            BasicTool::Point(mode) => self.marker_meta.read().mode == mode,
            BasicTool::Drawing(mode) => self.drawing.read().mode == mode,
        }
    }

    fn basic_action(&self, tool: BasicTool) -> AddMapAction {
        let mode = match tool {
            BasicTool::Drawing(mode) => {
                let style = self.drawing.read().style;
                return AddMapAction::DrawingPreset {
                    drawing: add_map_drawing(mode),
                    rgba: style.color.to_array(),
                    fill: style.fill,
                    stroke_width: style.stroke_width,
                };
            }
            BasicTool::Point(mode) => mode,
        };
        match mode {
            MarkerMode::None | MarkerMode::Dot => AddMapAction::QuickMarker {
                rgba: self.marker_meta.read().style.color.to_array(),
            },
            MarkerMode::Text => {
                let marker = self.marker_meta.read();
                AddMapAction::QuickText {
                    rgba: marker.style.color.to_array(),
                    value: marker.text_value.clone(),
                    size: marker.text_size.wire_value(),
                }
            }
            MarkerMode::Image => AddMapAction::ImagePreset,
            MarkerMode::MilSymbol => AddMapAction::QuickMilSymbol,
            MarkerMode::PhosphorIcon => phosphor_icon_action(self),
            MarkerMode::VehicleModel => vehicle_action(self),
        }
    }

    fn select_basic(&mut self, tool: BasicTool) {
        match tool {
            BasicTool::Point(mode) => match mode {
                MarkerMode::None | MarkerMode::Dot => self.select_dot(),
                MarkerMode::Text => self.select_text(),
                MarkerMode::Image => self.select_image_mode(),
                MarkerMode::MilSymbol => self.select_mil_symbol(),
                MarkerMode::PhosphorIcon => self.select_phosphor_icon(),
                MarkerMode::VehicleModel => self.select_vehicle_model(),
            },
            BasicTool::Drawing(mode) => self.start_drawing(mode),
        }
        self.requested_tab = Some(tool.tab());
    }
}

#[cfg(test)]
mod tests {
    use crate::ui::panels::feature_tools::FeatureType;
    use crate::ui::panels::feature_tools::basics::BasicTool;
    use felrax_core::map::{DrawMode, MarkerMode};

    #[test]
    fn every_basic_tool_is_found_by_its_own_name() {
        for tool in BasicTool::ALL {
            assert!(
                BasicTool::matching(tool.label()).contains(&tool),
                "{}",
                tool.label()
            );
        }
    }

    #[test]
    fn search_finds_basic_tools_of_both_tabs() {
        assert_eq!(BasicTool::matching("basic").len(), BasicTool::ALL.len());
        assert_eq!(
            BasicTool::matching("  POLYGON "),
            [BasicTool::Drawing(DrawMode::Shape)]
        );
        assert_eq!(
            BasicTool::matching("photo"),
            [BasicTool::Point(MarkerMode::Image)]
        );
        assert!(BasicTool::matching("no such tool").is_empty());
    }

    #[test]
    fn each_tab_lists_its_own_basic_tools() {
        for tab in [FeatureType::Symbols, FeatureType::Drawing] {
            let tools = BasicTool::of(tab);
            assert_eq!(tools.len(), 6);
            assert!(tools.iter().all(|tool| tool.tab() == tab));
        }
    }

    #[test]
    fn basic_names_are_unique_because_chip_ids_use_them() {
        let labels: std::collections::HashSet<_> =
            BasicTool::ALL.into_iter().map(BasicTool::label).collect();
        assert_eq!(labels.len(), BasicTool::ALL.len());
    }
}
