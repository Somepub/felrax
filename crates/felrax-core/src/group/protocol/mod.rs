#[cfg(feature = "mls")]
pub mod mls;
#[cfg(not(feature = "mls"))]
#[path = "mls_disabled.rs"]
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
    pub const fn is_available(self) -> bool {
        match self {
            Self::Mls => cfg!(feature = "mls"),
            Self::StaticGroupKey => true,
            Self::TransportOnly => cfg!(feature = "transport-only"),
        }
    }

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
            Self::Mls => "Forward-secure encryption for reliable, ordered networks",
            Self::StaticGroupKey => {
                "Independent AES-GCM packets for unreliable or out-of-order networks"
            }
            Self::TransportOnly => {
                "No Felrax encryption; use only when the transport already provides security"
            }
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
        Self::StaticGroupKey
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
        assert_eq!(GroupProtocol::default(), GroupProtocol::StaticGroupKey);
    }
}
