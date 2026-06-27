use crate::group::{Group, GroupId, PUBLIC_NAME};

use serde::{Deserialize, Serialize};

use std::collections::HashMap;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Groups {
    #[serde(default = "default_groups")]
    pub entries: HashMap<String, Group>,
}

impl Default for Groups {
    fn default() -> Self {
        Self {
            entries: default_groups(),
        }
    }
}

impl Groups {
    pub fn is_in_group(&self, group_id: GroupId) -> bool {
        self.entries.values().any(|g| g.id == group_id)
    }

    pub fn add(&mut self, name: impl Into<String>) {
        let name = name.into();

        self.entries
            .entry(name.clone())
            .or_insert(Group::new(&name));
    }

    pub fn remove(&mut self, name: &str) {
        if name.eq_ignore_ascii_case(PUBLIC_NAME) {
            return;
        }

        self.entries.remove(name);
    }

    pub fn active_send_groups(&self) -> Vec<u32> {
        self.entries
            .values()
            .filter(|g| g.enabled && g.send)
            .map(|g| g.id)
            .collect()
    }

    pub fn active_receive_groups(&self) -> Vec<u32> {
        self.entries
            .values()
            .filter(|g| g.enabled && g.receive)
            .map(|g| g.id)
            .collect()
    }
}

fn default_groups() -> HashMap<String, Group> {
    let mut map = HashMap::new();

    map.insert(PUBLIC_NAME.to_string(), Group::public());

    map
}
