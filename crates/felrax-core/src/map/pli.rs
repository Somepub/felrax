//! PLI state and updates for the map model.

use crate::{
    felrax_message::PliSymbolKind, map::renderer::{VehicleModelCategory, VehicleModelIdentity}, profile::{PliSymbolSettings, PliSymbolStyle},
};
use parking_lot::RwLock;
use std::{collections::HashMap, sync::Arc};
use web_time::{SystemTime, UNIX_EPOCH};

pub const PLI_STALE_AFTER_SECS: u64 = 30 * 60;
pub const PLI_REMOVE_AFTER_SECS: u64 = 60 * 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PliFreshness {
    Fresh,
    Stale,
    Expired,
}

impl PliFreshness {
    pub fn at(timestamp: u64, now: u64) -> Self {
        match now.saturating_sub(timestamp) {
            age if age > PLI_REMOVE_AFTER_SECS => Self::Expired,
            age if age >= PLI_STALE_AFTER_SECS => Self::Stale,
            _ => Self::Fresh,
        }
    }
}

#[derive(Debug, Clone)]
pub struct PliLocationUpdate {
    pub uid: String,
    pub callsign: String,
    pub lat: f64,
    pub lon: f64,
    pub ts: u64,
    pub received_at: u64,
    pub accuracy: Option<f64>,
    pub speed_mps: Option<f64>,
    pub course_degrees: Option<f64>,
    pub provider: Option<String>,
    pub elapsed_realtime_ns: Option<u64>,
    pub symbol: Option<PliSymbolAppearance>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PliSymbolAppearance {
    pub style: PliSymbolStyle,
    pub milsymbol_sidc: String,
    pub phosphor_icon: String,
}

impl From<&PliSymbolSettings> for PliSymbolAppearance {
    fn from(settings: &PliSymbolSettings) -> Self {
        let phosphor_icon = match settings.style {
            PliSymbolStyle::VehicleModel => vehicle_icon_without_heading(&settings.vehicle_model)
                .unwrap_or_else(default_pli_vehicle_icon),
            _ => settings.phosphor_icon.clone(),
        };
        Self {
            style: settings.style,
            milsymbol_sidc: settings.milsymbol_builder.to_sidc(),
            phosphor_icon,
        }
    }
}

impl PliSymbolAppearance {
    pub fn from_wire(
        style: i32,
        milsymbol_sidc: Option<String>,
        phosphor_icon: Option<String>,
    ) -> Self {
        let phosphor_icon = phosphor_icon.unwrap_or_default();
        let style = PliSymbolKind::try_from(style)
            .map(PliSymbolStyle::from)
            .unwrap_or_default();
        let style = if VehicleModelIdentity::is_icon_identifier(&phosphor_icon) {
            PliSymbolStyle::VehicleModel
        } else {
            style
        };
        let phosphor_icon = vehicle_icon_without_heading(&phosphor_icon).unwrap_or(phosphor_icon);
        Self {
            style,
            milsymbol_sidc: milsymbol_sidc.unwrap_or_default(),
            phosphor_icon,
        }
    }

    pub fn with_course_degrees(&self, course_degrees: Option<f64>) -> Self {
        let Some(mut model) = VehicleModelIdentity::from_icon_identifier(&self.phosphor_icon)
        else {
            return self.clone();
        };
        model.course_degrees = course_degrees
            .filter(|course| course.is_finite())
            .map(|course| course.round().rem_euclid(360.0) as u16);
        let mut appearance = self.clone();
        appearance.phosphor_icon = model.icon_identifier();
        appearance
    }
}

fn vehicle_icon_without_heading(value: &str) -> Option<String> {
    let mut model = VehicleModelIdentity::from_icon_identifier(value)?;
    model.course_degrees = None;
    Some(model.icon_identifier())
}

fn default_pli_vehicle_icon() -> String {
    VehicleModelIdentity {
        category: VehicleModelCategory::Aircraft,
        name: "A-10".to_owned(),
        course_degrees: None,
    }
    .icon_identifier()
}

impl From<PliSymbolKind> for PliSymbolStyle {
    fn from(style: PliSymbolKind) -> Self {
        match style {
            PliSymbolKind::Hexagon => Self::Hexagon,
            PliSymbolKind::Milsymbol => Self::Milsymbol,
            PliSymbolKind::Dot => Self::Dot,
            PliSymbolKind::PhosphorIcon => Self::PhosphorIcon,
            PliSymbolKind::VehicleModel => Self::VehicleModel,
        }
    }
}

impl From<PliSymbolStyle> for PliSymbolKind {
    fn from(style: PliSymbolStyle) -> Self {
        match style {
            PliSymbolStyle::Hexagon => Self::Hexagon,
            PliSymbolStyle::Milsymbol => Self::Milsymbol,
            PliSymbolStyle::Dot => Self::Dot,
            PliSymbolStyle::PhosphorIcon => Self::PhosphorIcon,
            PliSymbolStyle::VehicleModel => Self::VehicleModel,
        }
    }
}

#[derive(Debug, Clone)]
pub struct PliRecord {
    pub uid: String,
    pub callsign: String,
    pub lat: f64,
    pub lon: f64,
    pub ts: u64,
    pub received_at: u64,
    pub stale: bool,
    pub unread: bool,
}

#[derive(Debug, Clone)]
pub struct PliTickResult {
    pub stale_changed: Vec<(String, bool)>,
    pub removed: Vec<String>,
}

pub(crate) fn display_callsign(callsign: &str, uid: &str) -> String {
    let callsign = callsign.trim();
    if callsign.is_empty() {
        uid.chars().take(8).collect()
    } else {
        callsign.to_owned()
    }
}

impl PliTickResult {
    pub fn empty() -> Self {
        Self {
            stale_changed: Vec::new(),
            removed: Vec::new(),
        }
    }

    pub fn changed(&self) -> bool {
        !self.stale_changed.is_empty() || !self.removed.is_empty()
    }
}

#[derive(Default, Debug, Clone)]
pub struct PliState {
    entries: HashMap<String, PliRecord>,
}

pub type PliStateHandle = Arc<RwLock<PliState>>;

impl PliState {
    pub fn new() -> Self {
        Self {
            entries: HashMap::new(),
        }
    }

    pub fn entries(&self) -> &HashMap<String, PliRecord> {
        &self.entries
    }

    pub fn get(&self, uid: &str) -> Option<&PliRecord> {
        self.entries.get(uid)
    }

    pub fn get_mut(&mut self, uid: &str) -> Option<&mut PliRecord> {
        self.entries.get_mut(uid)
    }

    pub fn remove(&mut self, uid: &str) -> bool {
        self.entries.remove(uid).is_some()
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }

    pub fn mark_received(&mut self, uid: &str, received_at: u64) {
        if let Some(entry) = self.entries.get_mut(uid) {
            entry.received_at = received_at;
        }
    }

    pub fn update_callsign(&mut self, uid: &str, callsign: &str) -> bool {
        let Some(entry) = self.entries.get_mut(uid) else {
            return false;
        };
        if entry.callsign == callsign {
            return false;
        }
        entry.callsign = callsign.to_owned();
        true
    }

    pub fn upsert_location(&mut self, update: &PliLocationUpdate) -> PliRecord {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        self.upsert_location_at(update, now)
    }

    fn upsert_location_at(&mut self, update: &PliLocationUpdate, now: u64) -> PliRecord {
        let stale = PliFreshness::at(update.ts, now) != PliFreshness::Fresh;
        let entry = self
            .entries
            .entry(update.uid.clone())
            .or_insert_with(|| PliRecord {
                uid: update.uid.clone(),
                callsign: update.callsign.clone(),
                lat: update.lat,
                lon: update.lon,
                ts: update.ts,
                received_at: update.received_at,
                stale,
                unread: false,
            });

        entry.callsign = update.callsign.clone();
        entry.lat = update.lat;
        entry.lon = update.lon;
        entry.ts = update.ts;
        entry.received_at = update.received_at;
        entry.stale = stale;
        entry.clone()
    }

    pub fn set_unread(&mut self, uid: &str, unread: bool) -> bool {
        let Some(entry) = self.entries.get_mut(uid) else {
            return false;
        };

        if entry.unread == unread {
            return false;
        }

        entry.unread = unread;

        true
    }

    pub fn tick(&mut self) -> PliTickResult {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        self.tick_at(now)
    }

    fn tick_at(&mut self, now: u64) -> PliTickResult {
        let mut result = PliTickResult::empty();

        let mut remove = Vec::new();

        for (uid, entry) in self.entries.iter_mut() {
            let freshness = PliFreshness::at(entry.ts, now);
            let stale = freshness == PliFreshness::Stale;

            if stale != entry.stale {
                entry.stale = stale;

                result.stale_changed.push((uid.clone(), stale));
            }

            if freshness == PliFreshness::Expired {
                remove.push(uid.clone());
            }
        }

        for uid in &remove {
            self.entries.remove(uid);
        }

        result.removed = remove;

        result
    }

    pub fn all(&self) -> impl Iterator<Item = &PliRecord> {
        self.entries.values()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn update(ts: u64) -> PliLocationUpdate {
        PliLocationUpdate {
            uid: "peer".to_owned(),
            callsign: "Peer".to_owned(),
            lat: 59.0,
            lon: 24.0,
            ts,
            received_at: ts,
            accuracy: None,
            speed_mps: None,
            course_degrees: None,
            provider: None,
            elapsed_realtime_ns: None,
            symbol: None,
        }
    }

    #[test]
    fn freshness_transitions_at_thirty_minutes_and_one_hour() {
        let now = 10_000;
        assert_eq!(
            PliFreshness::at(now - PLI_STALE_AFTER_SECS + 1, now),
            PliFreshness::Fresh
        );
        assert_eq!(
            PliFreshness::at(now - PLI_STALE_AFTER_SECS, now),
            PliFreshness::Stale
        );
        assert_eq!(
            PliFreshness::at(now - PLI_REMOVE_AFTER_SECS, now),
            PliFreshness::Stale
        );
        assert_eq!(
            PliFreshness::at(now - PLI_REMOVE_AFTER_SECS - 1, now),
            PliFreshness::Expired
        );
    }

    #[test]
    fn tick_marks_stale_then_removes_expired_pli() {
        let mut state = PliState::new();
        state.upsert_location_at(&update(10_000), 10_000);

        let stale = state.tick_at(10_000 + PLI_STALE_AFTER_SECS);
        assert_eq!(stale.stale_changed, vec![("peer".to_owned(), true)]);
        assert!(stale.removed.is_empty());

        let expired = state.tick_at(10_000 + PLI_REMOVE_AFTER_SECS + 1);
        assert_eq!(expired.removed, vec!["peer".to_owned()]);
        assert!(state.get("peer").is_none());
    }
}
