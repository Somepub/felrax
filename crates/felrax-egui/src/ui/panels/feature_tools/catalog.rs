use crate::ui::components::tokens::S10;
use crate::ui::components::{ComponentInputs, MilSymbolBuilder, TextInputSpec, UiIcon, UiTheme};
use crate::ui::panels::feature_tools::basics::BasicTool;
use crate::ui::panels::feature_tools::preview::{
    FeaturePreviewChip, feature_preview_chip, graphic_icon,
};
use crate::ui::panels::feature_tools::{FeatureToolsPanel, FeatureType};
use crate::ui::widgets::AddMapAction;
use eframe::egui::{Id, RichText, Ui};
use felrax_core::milgraphics::{GraphicKind, GraphicSidc, GraphicTopic};
use felrax_core::milsymbol::{ControlPoint, control_points};

const SECTION_GAP: f32 = 22.0;

#[derive(Debug, Clone, Copy, PartialEq)]
enum CatalogItem {
    Point(&'static ControlPoint),
    Graphic(GraphicSidc),
}

impl CatalogItem {
    fn all() -> impl Iterator<Item = Self> {
        let points = control_points().iter().map(Self::Point);
        points.chain(GraphicSidc::all().iter().copied().map(Self::Graphic))
    }

    fn kind(self) -> GraphicKind {
        match self {
            Self::Point(_) => GraphicKind::Point,
            Self::Graphic(graphic) => graphic.kind(),
        }
    }

    fn topic(self) -> GraphicTopic {
        match self {
            Self::Point(point) => point.topic(),
            Self::Graphic(graphic) => graphic.topic(),
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Point(point) => point.label(),
            Self::Graphic(graphic) => graphic.label(),
        }
    }

    fn matches_search(self, query: &str) -> bool {
        match self {
            Self::Point(point) => point.matches_search(query),
            Self::Graphic(graphic) => graphic.matches_search(query),
        }
    }

    fn icon(self) -> UiIcon {
        match self {
            Self::Point(_) => UiIcon::MapPin,
            Self::Graphic(graphic) => graphic_icon(graphic),
        }
    }

    fn action(self) -> AddMapAction {
        match self {
            Self::Point(point) => AddMapAction::MilSymbolPreset {
                sidc: point.sidc(),
                label: point.label().to_owned(),
                outline: None,
                text_fields: Default::default(),
            },
            Self::Graphic(graphic) => AddMapAction::MilGraphicPreset {
                sidc: graphic.sidc().to_owned(),
                label: graphic.label().to_owned(),
                min_points: graphic.min_points(),
            },
        }
    }

    fn chip_id(self) -> Id {
        match self {
            Self::Point(point) => Id::unique(("control_point", point.code6())),
            Self::Graphic(graphic) => Id::unique(("graphic", graphic.name())),
        }
    }
}

fn topics_of(kind: GraphicKind) -> impl Iterator<Item = (GraphicTopic, Vec<CatalogItem>)> {
    GraphicTopic::ALL.into_iter().filter_map(move |topic| {
        let mut items: Vec<_> = CatalogItem::all()
            .filter(|item| item.kind() == kind && item.topic() == topic)
            .collect();
        if topic == GraphicTopic::MissionTasks {
            items.sort_by_key(|item| item.label());
        }
        (!items.is_empty()).then_some((topic, items))
    })
}

impl FeatureToolsPanel {
    pub(super) fn tool_catalog(
        &mut self,
        ui: &mut Ui,
        theme: UiTheme,
        tab: FeatureType,
        sections: &[(&str, GraphicKind)],
    ) {
        ComponentInputs::text_input(
            ui,
            theme,
            TextInputSpec::text(
                "feature_tools.graphic_search",
                "Search all points and drawings…",
            ),
            &mut self.graphic_search,
        );

        if !self.graphic_search.trim().is_empty() {
            self.search_results(ui, theme, tab);
            return;
        }

        ui.add_space(S10);
        self.basic_section(ui, theme, tab);

        for &(title, kind) in sections {
            ui.add_space(SECTION_GAP);
            self.section(ui, theme, title, |this, ui| {
                for (index, (topic, items)) in topics_of(kind).enumerate() {
                    if index > 0 {
                        ui.add_space(S10);
                    }
                    if this.topic_header(ui, theme, (kind, topic), items.len()) {
                        ui.add_space(S10);
                        this.catalog_grid(ui, theme, &items);
                    }
                }
            });
        }
    }

    fn search_results(&mut self, ui: &mut Ui, theme: UiTheme, tab: FeatureType) {
        let basics = BasicTool::matching(&self.graphic_search);
        let (points, graphics): (Vec<_>, Vec<_>) = CatalogItem::all()
            .filter(|item| item.matches_search(&self.graphic_search))
            .partition(|item| matches!(item, CatalogItem::Point(_)));
        if basics.is_empty() && points.is_empty() && graphics.is_empty() {
            ui.add_space(S10);
            ui.label(
                RichText::new("No matching points or drawings")
                    .size(13.0)
                    .color(theme.text_muted),
            );
            return;
        }
        if !basics.is_empty() {
            ui.add_space(SECTION_GAP);
            self.section(ui, theme, "BASIC", |this, ui| {
                this.basic_grid(ui, theme, &basics);
            });
        }
        let mut results = [("POINT SYMBOLS", points), ("GRAPHICS", graphics)];
        if tab == FeatureType::Drawing {
            results.reverse();
        }
        for (title, items) in results {
            if !items.is_empty() {
                ui.add_space(SECTION_GAP);
                self.section(ui, theme, title, |this, ui| {
                    this.catalog_grid(ui, theme, &items);
                });
            }
        }
    }

    fn topic_header(
        &mut self,
        ui: &mut Ui,
        theme: UiTheme,
        key: (GraphicKind, GraphicTopic),
        count: usize,
    ) -> bool {
        let open = self.open_topics.contains(&key);
        if Self::expandable_header(ui, theme, key, key.1.label(), count, open) {
            if open {
                self.open_topics.remove(&key);
            } else {
                self.open_topics.insert(key);
            }
        }
        self.open_topics.contains(&key)
    }

    fn catalog_grid(&mut self, ui: &mut Ui, theme: UiTheme, items: &[CatalogItem]) {
        let active_point = self.marker_meta.read().control_point();
        let active = active_point
            .map(CatalogItem::Point)
            .or(self.active_graphic().map(CatalogItem::Graphic));
        self.tool_grid(ui, items, |this, ui, item, width| {
            let is_active = active == Some(item);
            let clicked = feature_preview_chip(
                ui,
                FeaturePreviewChip {
                    theme,
                    chip_id: item.chip_id(),
                    label: item.label(),
                    fallback_icon: item.icon(),
                    active: is_active,
                    width,
                    action: &item.action(),
                    favorites_enabled: this.favorites_enabled,
                },
            );
            if clicked {
                match item {
                    CatalogItem::Point(point) => this.select_control_point(ui, point, is_active),
                    CatalogItem::Graphic(graphic) => this.start_graphic(graphic),
                }
            }
        });
    }

    fn select_control_point(&mut self, ui: &Ui, point: &ControlPoint, is_active: bool) {
        if is_active {
            self.marker_meta.write().cancel();
            return;
        }
        self.cancel_drawing();
        self.cancel_graphic();
        self.marker_meta.write().select_control_point(point);
        self.requested_tab = Some(FeatureType::Symbols);
        self.options_scroll_requested = true;
        MilSymbolBuilder::open_text_amplifiers(ui);
    }
}

#[cfg(test)]
mod tests {
    use crate::ui::panels::feature_tools::catalog::{CatalogItem, topics_of};
    use felrax_core::milgraphics::{GraphicKind, GraphicTopic};

    const KINDS: [GraphicKind; 3] = [GraphicKind::Point, GraphicKind::Line, GraphicKind::Area];

    #[test]
    fn every_graphic_and_point_is_in_exactly_one_expandable_group() {
        let grouped: Vec<_> = KINDS
            .into_iter()
            .flat_map(topics_of)
            .flat_map(|(_, items)| items)
            .collect();
        assert_eq!(grouped.len(), CatalogItem::all().count());
        for item in CatalogItem::all() {
            let found = grouped.iter().filter(|other| **other == item).count();
            assert_eq!(found, 1, "{}", item.label());
        }
    }

    #[test]
    fn chips_never_share_an_id() {
        let ids: std::collections::HashSet<_> =
            CatalogItem::all().map(CatalogItem::chip_id).collect();
        assert_eq!(ids.len(), CatalogItem::all().count());
    }

    #[test]
    fn mission_tasks_come_first_for_points_and_lines() {
        for kind in [GraphicKind::Point, GraphicKind::Line] {
            let (topic, items) = topics_of(kind).next().unwrap();
            assert_eq!(topic, GraphicTopic::MissionTasks);
            assert!(items.is_sorted_by_key(|item| item.label()));
        }
    }
}
