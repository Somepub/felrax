//! Parsing TAK preference files.

use super::package::Files;
use crate::profile::TakServerProtocol;
use std::collections::{BTreeMap, BTreeSet};

pub(crate) const STREAMS: &str = "cot_streams";
pub(crate) const APP: &str = "com.atakmap.app_preferences";

#[derive(Default, Debug)]
pub(crate) struct Prefs(BTreeMap<String, BTreeMap<String, String>>);

impl Prefs {
    pub(crate) fn read(files: &Files) -> Self {
        let mut prefs = Prefs::default();
        for (path, data) in files.with_extension(".pref") {
            let text = String::from_utf8_lossy(data);
            match roxmltree::Document::parse(&text) {
                Ok(document) => prefs.add(&document),
                Err(err) => log::debug!("skipping unreadable TAK preference file {path}: {err}"),
            }
        }
        prefs
    }

    fn add(&mut self, document: &roxmltree::Document) {
        for preference in document
            .descendants()
            .filter(|node| node.has_tag_name("preference"))
        {
            let name = preference.attribute("name").unwrap_or_default().to_string();
            let entries = self.0.entry(name).or_default();
            for entry in preference
                .descendants()
                .filter(|node| node.has_tag_name("entry"))
            {
                let Some(key) = entry.attribute("key").filter(|key| !key.is_empty()) else {
                    continue;
                };
                let value: String = entry
                    .descendants()
                    .filter(|node| node.is_text())
                    .filter_map(|node| node.text())
                    .collect();
                entries.insert(key.to_string(), value.trim().to_string());
            }
        }
    }

    pub(crate) fn get(&self, preference: &str, key: &str) -> Option<&str> {
        self.0
            .get(preference)
            .and_then(|entries| entries.get(key))
            .map(String::as_str)
    }

    pub(crate) fn stream_indices(&self) -> Vec<u32> {
        let Some(streams) = self.0.get(STREAMS) else {
            return Vec::new();
        };
        streams
            .keys()
            .filter_map(|key| key.strip_prefix("connectString"))
            .filter(|index| !index.is_empty() && index.bytes().all(|b| b.is_ascii_digit()))
            .filter_map(|index| index.parse().ok())
            .collect::<BTreeSet<u32>>()
            .into_iter()
            .collect()
    }

    pub(crate) fn pick(&self, index: u32, key: &str, app_key: &str) -> Option<&str> {
        self.get(STREAMS, &format!("{}{}", key, index))
            .filter(|value| !value.is_empty())
            .or_else(|| self.get(APP, app_key).filter(|value| !value.is_empty()))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Target {
    pub(crate) host: String,
    pub(crate) port: u16,
    pub(crate) protocol: TakServerProtocol,
}

impl Target {
    pub(crate) fn parse(raw: &str) -> Option<Self> {
        let mut parts: Vec<&str> = raw.trim().split(':').collect();
        if parts.len() < 2 {
            return None;
        }
        let mut protocol = TakServerProtocol::Ssl;
        if parts.len() >= 3 {
            let last = parts.pop().unwrap_or_default();
            protocol = match last.to_ascii_lowercase().as_str() {
                "tcp" | "stcp" => TakServerProtocol::Tcp,
                "quic" => TakServerProtocol::Quic,
                _ => TakServerProtocol::Ssl,
            };
        }
        let port = parts.pop()?;
        let host = parts.join(":");
        let host = host.trim_start_matches('[').trim_end_matches(']');
        if host.is_empty() || port.is_empty() || !port.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        Some(Self {
            host: host.to_string(),
            port: port.parse().ok()?,
            protocol,
        })
    }
}
