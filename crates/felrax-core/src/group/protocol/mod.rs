pub mod mls;
mod shared_key;

use serde::{Deserialize, Serialize};
pub use shared_key::SharedGroupKey;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum GroupProtocol {
    Mls,
    StaticGroupKey,
    TransportOnly,
}

impl GroupProtocol {
    pub const fn code(self) -> u32 {
        match self {
            Self::Mls => 0,
            Self::StaticGroupKey => 1,
            Self::TransportOnly => 2,
        }
    }

    pub const fn from_code(code: u32) -> Option<Self> {
        match code {
            0 => Some(Self::Mls),
            1 => Some(Self::StaticGroupKey),
            2 => Some(Self::TransportOnly),
            _ => None,
        }
    }

    pub const fn is_mls(self) -> bool {
        matches!(self, Self::Mls)
    }

    pub const fn is_stateless(self) -> bool {
        matches!(self, Self::StaticGroupKey | Self::TransportOnly)
    }

    pub const fn requires_group_key(self) -> bool {
        matches!(self, Self::StaticGroupKey)
    }

    pub const fn preserves_order(self) -> bool {
        matches!(self, Self::Mls)
    }

    pub const fn accepts_out_of_order(self) -> bool {
        self.is_stateless()
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Mls => "MLS",
            Self::StaticGroupKey => "Shared key (AES-128-GCM)",
            Self::TransportOnly => "Transport passthrough",
        }
    }

    pub const fn description(self) -> &'static str {
        match self {
            Self::Mls => "Ordered ratcheting group encryption",
            Self::StaticGroupKey => "Per-packet AES-128-GCM with one shared group key",
            Self::TransportOnly => "No Felrax group encryption; transport handles security",
        }
    }

    pub const fn compact_label(self) -> &'static str {
        match self {
            Self::Mls => "MLS",
            Self::StaticGroupKey => "AES-GCM",
            Self::TransportOnly => "Transport",
        }
    }
}

impl Default for GroupProtocol {
    fn default() -> Self {
        Self::Mls
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupProtocolConfig {
    #[serde(default = "default_true")]
    pub mls: bool,
    #[serde(default = "default_true")]
    pub static_group_key: bool,
    #[serde(default = "default_true")]
    pub transport_only: bool,
}

const fn default_true() -> bool {
    true
}

impl Default for GroupProtocolConfig {
    fn default() -> Self {
        Self {
            mls: true,
            static_group_key: true,
            transport_only: true,
        }
    }
}

impl GroupProtocolConfig {
    pub const fn from_mask(mask: u32) -> Self {
        Self {
            mls: mask & 1 != 0,
            static_group_key: mask & 2 != 0,
            transport_only: mask & 4 != 0,
        }
    }

    pub const fn mask(self) -> u32 {
        (if self.mls { 1 } else { 0 })
            | (if self.static_group_key { 2 } else { 0 })
            | (if self.transport_only { 4 } else { 0 })
    }

    pub fn allows(self, protocol: GroupProtocol) -> bool {
        match protocol {
            GroupProtocol::Mls => self.mls,
            GroupProtocol::StaticGroupKey => self.static_group_key,
            GroupProtocol::TransportOnly => self.transport_only,
        }
    }

    pub fn first_enabled(self) -> Option<GroupProtocol> {
        [
            GroupProtocol::Mls,
            GroupProtocol::StaticGroupKey,
            GroupProtocol::TransportOnly,
        ]
        .into_iter()
        .find(|protocol| self.allows(*protocol))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn protocol_codes_and_masks_are_stable() {
        assert_eq!(GroupProtocol::from_code(0), Some(GroupProtocol::Mls));
        assert_eq!(
            GroupProtocol::from_code(1),
            Some(GroupProtocol::StaticGroupKey)
        );
        assert_eq!(
            GroupProtocol::from_code(2),
            Some(GroupProtocol::TransportOnly)
        );
        assert_eq!(GroupProtocol::from_code(3), None);
        assert_eq!(GroupProtocolConfig::default().mask(), 7);
        assert_eq!(GroupProtocolConfig::from_mask(5).mask(), 5);
    }
}
