use serde::{Deserialize, Serialize};

pub type GroupId = u32;

pub const UNSET: GroupId = 0;
pub const PUBLIC_ID: GroupId = 1008216875;
pub const PUBLIC_NAME: &str = "Public";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Group {
    pub id: GroupId,
    pub name: String,
    pub receive: bool,
    pub send: bool,
    pub enabled: bool,
}

impl Group {
    pub fn new(name: &str) -> Self {
        Self {
            id: Group::group_id(name),
            name: name.to_string(),
            receive: true,
            send: true,
            enabled: true,
        }
    }

    pub fn public() -> Self {
        Self {
            id: PUBLIC_ID,
            name: PUBLIC_NAME.to_string(),
            receive: true,
            send: true,
            enabled: true,
        }
    }

    pub fn group_id(name: &str) -> GroupId {
        let name = name.trim();
        let id = crc32fast::hash(name.as_bytes());
        id
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn public_is_not_unset() {
        assert_ne!(Group::group_id(PUBLIC_NAME), UNSET);
    }

    #[test]
    fn same_name_same_id() {
        assert_eq!(Group::group_id("Alpha"), Group::group_id("Alpha"));
    }

    #[test]
    fn is_public_id() {
        assert_ne!(Group::group_id(PUBLIC_NAME), PUBLIC_ID);
    }
}
