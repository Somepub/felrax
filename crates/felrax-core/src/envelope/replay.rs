//! A 128-sequence sliding replay window for each group and full sender public key.

use crate::group::GroupId;
use std::collections::HashMap;

const REPLAY_WINDOW_BITS: u64 = 128;

#[derive(Clone, Copy, Debug, Default)]
struct SenderWindow {
    highest: u64,
    seen: u128,
}

#[derive(Debug, Default)]
pub struct ReplayGuard {
    windows: HashMap<(GroupId, [u8; 32]), SenderWindow>,
}

impl ReplayGuard {
    /// Mark a sequence seen, accepting reordered messages once within the window.
    ///
    /// Bit zero represents the highest sequence; older values move toward bit
    /// 127 as the window advances. Call only after authenticating the sender.
    pub fn accept(&mut self, group: GroupId, sender: [u8; 32], sequence: u64) -> bool {
        if sequence == 0 {
            return false;
        }

        let window = self.windows.entry((group, sender)).or_default();
        if window.highest == 0 {
            window.highest = sequence;
            window.seen = 1;
            return true;
        }

        if sequence > window.highest {
            let shift = sequence - window.highest;
            window.seen = if shift >= REPLAY_WINDOW_BITS {
                1
            } else {
                (window.seen << shift) | 1
            };
            window.highest = sequence;
            return true;
        }

        let age = window.highest - sequence;
        if age >= REPLAY_WINDOW_BITS {
            return false;
        }

        let bit = 1_u128 << age;
        if window.seen & bit != 0 {
            return false;
        }

        window.seen |= bit;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::ReplayGuard;

    #[test]
    fn accepts_reordered_once_and_rejects_duplicates_and_stale_sequences() {
        let mut guard = ReplayGuard::default();
        let sender = [7; 32];

        assert!(guard.accept(42, sender, 100));
        assert!(guard.accept(42, sender, 102));
        assert!(guard.accept(42, sender, 101));
        assert!(!guard.accept(42, sender, 101));
        assert!(guard.accept(42, sender, 230));
        assert!(!guard.accept(42, sender, 101));
    }
}
