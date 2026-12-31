use crate::milgraphics::{GraphicSidc, GraphicTopic};
use crate::milsymbol::{
    MilSymbolBuilderState, control_measures, lookup_icon, selectable_main_icon,
};
use std::sync::OnceLock;

const SYMBOL_SET: &str = "25";
const SHORT_FAMILY_CHARS: usize = 20;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ControlPoint {
    code6: &'static str,
    path: &'static str,
    topic: GraphicTopic,
    label: String,
    search_text: String,
}

pub fn control_points() -> &'static [ControlPoint] {
    static POINTS: OnceLock<Vec<ControlPoint>> = OnceLock::new();
    POINTS.get_or_init(|| {
        control_measures()
            .iter()
            .filter(|row| {
                row.geometry == "Point" && selectable_main_icon(SYMBOL_SET, &row.code6).is_some()
            })
            .filter_map(|row| ControlPoint::new(&row.code6, &row.label))
            .filter(|point| GraphicSidc::from_code(&point.sidc()).is_none())
            .collect()
    })
}

impl ControlPoint {
    fn new(code6: &'static str, path: &'static str) -> Option<Self> {
        let topic = GraphicTopic::from_entity(code6)?;
        let name = path.split_once(" / ").map_or(path, |(_, name)| name);
        let label = match name.rsplit_once(" / ") {
            Some((family, member)) if family.chars().count() <= SHORT_FAMILY_CHARS => {
                format!("{family}: {member}")
            }
            Some((family, member)) => format!("{member} ({family})"),
            None => name.to_owned(),
        };
        let mut search_text = format!("{path} {code6} {}", drawn_text(code6)).to_lowercase();
        if search_text.contains("target") {
            search_text.push_str(" tgt");
        }
        Some(Self {
            code6,
            path,
            topic,
            label,
            search_text,
        })
    }

    pub fn from_sidc(sidc: &str) -> Option<&'static Self> {
        let code6 = sidc
            .get(10..16)
            .filter(|_| sidc.get(4..6) == Some(SYMBOL_SET))?;
        control_points().iter().find(|point| point.code6 == code6)
    }

    pub fn code6(&self) -> &'static str {
        self.code6
    }

    pub fn path(&self) -> &'static str {
        self.path
    }

    pub fn topic(&self) -> GraphicTopic {
        self.topic
    }

    pub fn label(&self) -> &str {
        &self.label
    }

    pub fn builder_state(&self) -> MilSymbolBuilderState {
        MilSymbolBuilderState {
            symbol_set: SYMBOL_SET.to_owned(),
            main_icon_code6: self.code6.to_owned(),
            ..Default::default()
        }
    }

    pub fn sidc(&self) -> String {
        self.builder_state().to_sidc()
    }

    pub fn matches_search(&self, query: &str) -> bool {
        let query = query.to_lowercase();
        let (numbers, words): (Vec<_>, Vec<_>) = query
            .split_whitespace()
            .partition(|word| is_short_number(word));
        let wanted = if words.is_empty() { numbers } else { words };
        wanted.iter().all(|word| self.search_text.contains(word))
    }
}

fn is_short_number(word: &str) -> bool {
    word.len() < 3 && word.bytes().all(|byte| byte.is_ascii_digit())
}

fn drawn_text(code6: &str) -> String {
    let svg = lookup_icon(true, SYMBOL_SET, code6).map_or("", |icon| icon.svg.as_str());
    svg.split("</text>")
        .filter_map(|part| part.split_once("<text")?.1.split_once('>'))
        .map(|(_, text)| text)
        .collect::<Vec<_>>()
        .join(" ")
}
