use crate::ui::components::tokens::{R8, S10, SW};
use crate::ui::components::{
    ComponentIcons, ComponentInputs, MilSymbolBuilder, TextInputSpec, UiIcon, UiTheme,
};
use crate::ui::panels::feature_tools::preview::{
    FeaturePreviewChip, feature_preview_chip, graphic_icon,
};
use crate::ui::panels::feature_tools::{FeatureToolsPanel, FeatureType};
use crate::ui::widgets::AddMapAction;
use eframe::egui::{Align2, FontId, Id, RichText, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use felrax_core::milgraphics::{GraphicKind, GraphicSidc, GraphicTopic};
use felrax_core::milsymbol::{ControlPoint, control_points};

const TOPIC_HEADER_H: f32 = 38.0;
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
    pub(super) fn graphic_sections(
        &mut self,
        ui: &mut Ui,
        theme: UiTheme,
        sections: &[(&str, GraphicKind)],
    ) {
        ComponentInputs::text_input(
            ui,
            theme,
            TextInputSpec::text(
                "feature_tools.graphic_search",
                "Search all graphics and points…",
            ),
            &mut self.graphic_search,
        );

        if !self.graphic_search.trim().is_empty() {
            self.search_results(ui, theme, sections);
            return;
        }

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

    fn search_results(&mut self, ui: &mut Ui, theme: UiTheme, sections: &[(&str, GraphicKind)]) {
        let (points, graphics): (Vec<_>, Vec<_>) = CatalogItem::all()
            .filter(|item| item.matches_search(&self.graphic_search))
            .partition(|item| matches!(item, CatalogItem::Point(_)));
        if points.is_empty() && graphics.is_empty() {
            ui.add_space(S10);
            ui.label(
                RichText::new("No matching graphics")
                    .size(13.0)
                    .color(theme.text_muted),
            );
            return;
        }
        let mut results = [("POINT SYMBOLS", points), ("GRAPHICS", graphics)];
        if sections.iter().all(|(_, kind)| *kind != GraphicKind::Point) {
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
        let (_, rect) = ui.allocate_space(vec2(ui.available_width(), TOPIC_HEADER_H));
        let response = ui.interact(
            rect,
            ui.scope_id().with(("graphic_topic", key)),
            Sense::click(),
        );
        if response.clicked() && !self.open_topics.remove(&key) {
            self.open_topics.insert(key);
        }
        let open = self.open_topics.contains(&key);
        let fill = if response.hovered() {
            theme.secondary_hover
        } else {
            theme.secondary
        };
        let painter = ui.painter();
        painter.rect_filled(rect, R8, fill);
        painter.rect_stroke(rect, R8, Stroke::new(SW, theme.border), StrokeKind::Inside);
        painter.text(
            pos2(rect.left() + 14.0, rect.center().y),
            Align2::LEFT_CENTER,
            key.1.label(),
            FontId::proportional(13.0),
            theme.text,
        );
        painter.text(
            pos2(rect.right() - 34.0, rect.center().y),
            Align2::RIGHT_CENTER,
            count,
            FontId::proportional(12.0),
            theme.text_muted,
        );
        let caret = if open {
            UiIcon::CaretDown
        } else {
            UiIcon::CaretRight
        };
        ComponentIcons::paint(
            ui,
            pos2(rect.right() - 16.0, rect.center().y),
            caret,
            theme.text_muted,
            13.0,
        );
        open
    }

    fn catalog_grid(&mut self, ui: &mut Ui, theme: UiTheme, items: &[CatalogItem]) {
        let width = self.tool_chip_width(ui);
        let active_point = self.marker_meta.read().control_point();
        let active = active_point
            .map(CatalogItem::Point)
            .or(self.active_graphic().map(CatalogItem::Graphic));
        for (index, row) in items.chunks(self.tool_columns()).enumerate() {
            if index > 0 {
                ui.add_space(S10);
            }
            ui.horizontal(|ui| {
                for &item in row {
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
                            favorites_enabled: self.favorites_enabled,
                        },
                    );
                    if clicked {
                        match item {
                            CatalogItem::Point(point) => {
                                self.select_control_point(ui, point, is_active);
                            }
                            CatalogItem::Graphic(graphic) => self.start_graphic(graphic),
                        }
                    }
                }
            });
        }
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
