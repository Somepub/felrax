//! Select satellite and network providers using fix age and fresh recovery probes.

use web_time::{Duration, Instant};

const SATELLITE_RECOVERY_STABILITY: Duration = Duration::from_secs(2);
const SATELLITE_PROBE_MAX_GAP: Duration = Duration::from_secs(8);
const ANDROID_GNSS_LOSS_GRACE: Duration = Duration::from_secs(15);
const DEFAULT_SATELLITE_SIGNAL_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProviderPreference {
    Auto,
    SatelliteOnly,
    Serial,
    Radio,
    NetworkOnly,
}

impl ProviderPreference {
    pub fn from_source(source: i32) -> Self {
        match source {
            1 => Self::SatelliteOnly,
            2 => Self::NetworkOnly,
            3 => Self::Serial,
            _ => Self::Auto,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProviderChannel {
    Satellite,
    Network,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProviderAction {
    Select(ProviderChannel),
    Stop,
}

pub struct LocationCoordinator {
    enabled: bool,
    preference: ProviderPreference,
    active: Option<ProviderChannel>,
    satellite_available: bool,
    satellite_recovery: Option<(Instant, Instant)>,
    satellite_acquisition: Option<(Duration, Instant)>,
    network_available: bool,
    active_since: Instant,
    last_fix: Option<Instant>,
    satellite_timeout: Duration,
}

impl LocationCoordinator {
    pub fn new() -> Self {
        let now = Instant::now();
        Self {
            enabled: false,
            preference: ProviderPreference::Auto,
            active: None,
            satellite_available: true,
            satellite_recovery: None,
            satellite_acquisition: None,
            network_available: true,
            active_since: now,
            last_fix: None,
            satellite_timeout: DEFAULT_SATELLITE_SIGNAL_TIMEOUT,
        }
    }

    pub fn configure(
        &mut self,
        enabled: bool,
        interval: Duration,
        preference: ProviderPreference,
    ) -> Option<ProviderAction> {
        self.configure_at(enabled, interval, preference, Instant::now())
    }

    pub fn configure_at(
        &mut self,
        enabled: bool,
        interval: Duration,
        preference: ProviderPreference,
        now: Instant,
    ) -> Option<ProviderAction> {
        let keep_active = self.enabled && self.preference == preference && self.active.is_some();
        self.enabled = enabled;
        self.preference = preference;
        self.satellite_timeout = satellite_timeout_for(interval);
        if !enabled {
            self.stop();
            return Some(ProviderAction::Stop);
        }
        if keep_active {
            return None;
        }
        self.select_at(self.preferred_provider(), now)
    }

    pub fn stop(&mut self) {
        self.enabled = false;
        self.active = None;
        self.last_fix = None;
        self.satellite_recovery = None;
        self.satellite_acquisition = None;
    }

    pub fn observe_fix(&mut self, provider: ProviderChannel) {
        self.observe_fix_at(provider, Instant::now());
    }

    pub fn observe_fix_age(&mut self, provider: ProviderChannel, age: Duration) {
        let now = Instant::now();
        self.observe_fix_with_age_at(provider, age, now);
    }

    pub fn observe_fix_at(&mut self, provider: ProviderChannel, now: Instant) {
        self.observe_fix_with_age_at(provider, Duration::ZERO, now);
    }

    fn observe_fix_with_age_at(&mut self, provider: ProviderChannel, age: Duration, now: Instant) {
        self.set_available(provider, true);
        if self.active.is_none() {
            self.active = Some(provider);
            self.active_since = now;
        }
        if self.active == Some(provider)
            && let Some(fix_at) = now.checked_sub(age)
            && self.last_fix.is_none_or(|last| fix_at > last)
        {
            self.last_fix = Some(fix_at);
        }
    }

    #[cfg(any(target_os = "android", test))]
    pub(super) fn set_satellite_acquisition(&mut self, interval: Duration, now: Instant) {
        if self.active == Some(ProviderChannel::Satellite)
            && self
                .satellite_acquisition
                .is_none_or(|(current, _)| current != interval)
        {
            self.satellite_acquisition = Some((interval, now));
        }
    }

    pub fn observe_availability(
        &mut self,
        provider: ProviderChannel,
        available: bool,
    ) -> Option<ProviderAction> {
        self.observe_availability_at(provider, available, Instant::now())
    }

    pub fn observe_availability_at(
        &mut self,
        provider: ProviderChannel,
        available: bool,
        now: Instant,
    ) -> Option<ProviderAction> {
        self.set_available(provider, available);
        if !self.enabled {
            return None;
        }
        if !available && self.active == Some(provider) {
            return self.select_at(self.fallback_provider(provider), now);
        }
        if available && self.active.is_none() {
            return self.select_at(self.preferred_provider(), now);
        }
        None
    }

    pub fn observe_signal(&mut self, provider: ProviderChannel, available: bool) {
        self.observe_signal_at(provider, available, Instant::now());
    }

    /// Record a distinct satellite recovery fix, or clear recovery evidence on signal loss.
    pub fn observe_signal_at(&mut self, provider: ProviderChannel, available: bool, now: Instant) {
        if provider != ProviderChannel::Satellite {
            return;
        }
        if !available {
            self.satellite_recovery = None;
        } else if self.enabled
            && self.preference == ProviderPreference::Auto
            && self.active == Some(ProviderChannel::Network)
        {
            let since = match self.satellite_recovery {
                Some((since, latest)) if now.duration_since(latest) <= SATELLITE_PROBE_MAX_GAP => {
                    since
                }
                _ => now,
            };
            self.satellite_recovery = Some((since, now));
            self.satellite_available = true;
        }
    }

    pub fn tick(&mut self) -> Option<ProviderAction> {
        self.tick_at(Instant::now())
    }

    pub fn tick_at(&mut self, now: Instant) -> Option<ProviderAction> {
        if !self.enabled || self.preference != ProviderPreference::Auto {
            return None;
        }
        match self.active {
            Some(ProviderChannel::Satellite) => {
                let (timeout, cadence_since) = self.satellite_acquisition.map_or(
                    (self.satellite_timeout, self.active_since),
                    |(interval, since)| {
                        // Tolerate short gaps only after a fix from this GNSS session.
                        // A cached position predating selection must not delay initial fallback.
                        let minimum = if self.last_fix.is_some_and(|fix| fix >= self.active_since) {
                            ANDROID_GNSS_LOSS_GRACE
                        } else {
                            DEFAULT_SATELLITE_SIGNAL_TIMEOUT
                        };
                        (interval.saturating_mul(2).max(minimum), since)
                    },
                );
                // Allow a full interval after changing cadence, even if the previous fix is older.
                let reference = self
                    .last_fix
                    .unwrap_or(self.active_since)
                    .max(self.active_since)
                    .max(cadence_since);
                if self.network_available && now.duration_since(reference) >= timeout {
                    return self.select_at(Some(ProviderChannel::Network), now);
                }
            }
            Some(ProviderChannel::Network)
                if self.satellite_available
                    && self.satellite_recovery.is_some_and(|(first, latest)| {
                        latest.duration_since(first) >= SATELLITE_RECOVERY_STABILITY
                            && now.duration_since(latest) <= SATELLITE_PROBE_MAX_GAP
                    }) =>
            {
                return self.select_at(Some(ProviderChannel::Satellite), now);
            }
            None => return self.select_at(self.preferred_provider(), now),
            Some(ProviderChannel::Network) => {}
        }
        None
    }

    pub fn active(&self) -> Option<ProviderChannel> {
        self.active
    }

    pub fn action_is_current(&self, action: ProviderAction) -> bool {
        match action {
            ProviderAction::Select(provider) => self.active == Some(provider),
            ProviderAction::Stop => self.active.is_none(),
        }
    }

    fn select_at(
        &mut self,
        provider: Option<ProviderChannel>,
        now: Instant,
    ) -> Option<ProviderAction> {
        if self.active == provider {
            return None;
        }
        let had_active = self.active.is_some();
        self.active = provider;
        self.active_since = now;
        self.last_fix = None;
        self.satellite_recovery = None;
        self.satellite_acquisition = None;
        provider
            .map(ProviderAction::Select)
            .or_else(|| had_active.then_some(ProviderAction::Stop))
    }

    fn preferred_provider(&self) -> Option<ProviderChannel> {
        match self.preference {
            ProviderPreference::Auto => self
                .satellite_available
                .then_some(ProviderChannel::Satellite)
                .or_else(|| self.network_available.then_some(ProviderChannel::Network)),
            ProviderPreference::SatelliteOnly => self
                .satellite_available
                .then_some(ProviderChannel::Satellite),
            ProviderPreference::Serial => self
                .satellite_available
                .then_some(ProviderChannel::Satellite),
            ProviderPreference::Radio => self
                .satellite_available
                .then_some(ProviderChannel::Satellite),
            ProviderPreference::NetworkOnly => {
                self.network_available.then_some(ProviderChannel::Network)
            }
        }
    }

    fn fallback_provider(&self, failed: ProviderChannel) -> Option<ProviderChannel> {
        if self.preference != ProviderPreference::Auto {
            return None;
        }
        match failed {
            ProviderChannel::Satellite => {
                self.network_available.then_some(ProviderChannel::Network)
            }
            ProviderChannel::Network => self
                .satellite_available
                .then_some(ProviderChannel::Satellite),
        }
    }

    fn set_available(&mut self, provider: ProviderChannel, available: bool) {
        match provider {
            ProviderChannel::Satellite => {
                self.satellite_available = available;
                if !available {
                    self.satellite_recovery = None;
                }
            }
            ProviderChannel::Network => self.network_available = available,
        }
    }
}

fn satellite_timeout_for(interval: Duration) -> Duration {
    let interval_timeout = interval.saturating_mul(2);
    interval_timeout.clamp(DEFAULT_SATELLITE_SIGNAL_TIMEOUT, Duration::from_secs(10))
}

impl Default for LocationCoordinator {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Duration, Instant, LocationCoordinator, ProviderAction, ProviderChannel, ProviderPreference,
    };
    #[test]
    fn auto_falls_back_and_requires_two_recovery_fixes() {
        let start = Instant::now();
        let mut coordinator = LocationCoordinator::new();
        assert_eq!(
            coordinator.configure_at(
                true,
                Duration::from_secs(1),
                ProviderPreference::Auto,
                start,
            ),
            Some(ProviderAction::Select(ProviderChannel::Satellite))
        );
        coordinator.observe_signal_at(ProviderChannel::Satellite, false, start);
        assert_eq!(coordinator.tick_at(start + Duration::from_secs(4)), None);
        assert_eq!(
            coordinator.tick_at(start + Duration::from_secs(5)),
            Some(ProviderAction::Select(ProviderChannel::Network))
        );
        coordinator.observe_signal_at(
            ProviderChannel::Satellite,
            true,
            start + Duration::from_secs(10),
        );
        assert_eq!(coordinator.tick_at(start + Duration::from_secs(12)), None);
        coordinator.observe_signal_at(
            ProviderChannel::Satellite,
            true,
            start + Duration::from_secs(15),
        );
        assert_eq!(
            coordinator.tick_at(start + Duration::from_secs(15)),
            Some(ProviderAction::Select(ProviderChannel::Satellite))
        );
    }

    #[test]
    fn android_brief_gnss_gaps_do_not_switch_to_network() {
        let start = Instant::now();
        let at = |seconds| start + Duration::from_secs(seconds);
        let mut coordinator = LocationCoordinator::new();
        coordinator.configure_at(
            true,
            Duration::from_secs(1),
            ProviderPreference::Auto,
            start,
        );
        coordinator.set_satellite_acquisition(Duration::from_secs(1), start);
        coordinator.observe_fix_at(ProviderChannel::Satellite, at(1));
        assert_eq!(coordinator.tick_at(at(6)), None);
        coordinator.observe_fix_at(ProviderChannel::Satellite, at(8));
        assert_eq!(coordinator.tick_at(at(22)), None);
        assert_eq!(
            coordinator.tick_at(at(23)),
            Some(ProviderAction::Select(ProviderChannel::Network))
        );
        coordinator.observe_signal_at(ProviderChannel::Satellite, true, at(24));
        coordinator.observe_signal_at(ProviderChannel::Satellite, true, at(26));
        assert_eq!(
            coordinator.tick_at(at(26)),
            Some(ProviderAction::Select(ProviderChannel::Satellite))
        );
    }

    #[test]
    fn android_cached_fix_and_disabled_gps_do_not_delay_fallback() {
        let start = Instant::now();
        let mut coordinator = LocationCoordinator::new();
        coordinator.configure_at(
            true,
            Duration::from_secs(1),
            ProviderPreference::Auto,
            start,
        );
        coordinator.set_satellite_acquisition(Duration::from_secs(1), start);
        coordinator.observe_fix_with_age_at(
            ProviderChannel::Satellite,
            Duration::from_secs(3),
            start + Duration::from_secs(1),
        );
        assert_eq!(
            coordinator.tick_at(start + Duration::from_secs(5)),
            Some(ProviderAction::Select(ProviderChannel::Network))
        );

        let mut coordinator = LocationCoordinator::new();
        coordinator.configure_at(
            true,
            Duration::from_secs(1),
            ProviderPreference::Auto,
            start,
        );
        coordinator.set_satellite_acquisition(Duration::from_secs(1), start);
        coordinator.observe_fix_at(ProviderChannel::Satellite, start);
        assert_eq!(
            coordinator.observe_availability_at(ProviderChannel::Satellite, false, start),
            Some(ProviderAction::Select(ProviderChannel::Network))
        );
    }

    #[test]
    fn auto_waits_for_android_acquisition_and_preserves_fallback_on_reconfigure() {
        let start = Instant::now();
        for interval in [15, 30] {
            let at = |seconds| start + Duration::from_secs(seconds);
            let mut coordinator = LocationCoordinator::new();
            coordinator.configure_at(
                true,
                Duration::from_secs(1),
                ProviderPreference::Auto,
                start,
            );
            coordinator.observe_fix_at(ProviderChannel::Satellite, start);
            coordinator.set_satellite_acquisition(Duration::from_secs(interval), start);
            assert_eq!(coordinator.tick_at(at(interval)), None);
            coordinator.observe_fix_at(ProviderChannel::Satellite, at(interval));
            assert_eq!(coordinator.tick_at(at(interval * 3 - 1)), None);
            assert_eq!(
                coordinator.tick_at(at(interval * 3)),
                Some(ProviderAction::Select(ProviderChannel::Network))
            );
            assert_eq!(
                coordinator.configure_at(
                    true,
                    Duration::from_secs(1),
                    ProviderPreference::Auto,
                    at(interval * 3 + 1)
                ),
                None
            );
            assert_eq!(coordinator.active(), Some(ProviderChannel::Network));
        }
    }

    #[test]
    fn expired_recovery_evidence_does_not_switch_provider() {
        let start = Instant::now();
        let at = |seconds| start + Duration::from_secs(seconds);
        let mut coordinator = LocationCoordinator::new();
        coordinator.configure_at(
            true,
            Duration::from_secs(1),
            ProviderPreference::Auto,
            start,
        );
        coordinator.tick_at(at(5));
        coordinator.observe_signal_at(ProviderChannel::Satellite, true, at(6));
        coordinator.observe_signal_at(ProviderChannel::Satellite, true, at(16));
        assert_eq!(coordinator.tick_at(at(17)), None);
        coordinator.observe_signal_at(ProviderChannel::Satellite, true, at(21));
        assert_eq!(coordinator.tick_at(at(30)), None);
    }

    #[test]
    fn explicit_source_does_not_fallback() {
        let start = Instant::now();
        let mut coordinator = LocationCoordinator::new();
        coordinator.configure_at(
            true,
            Duration::from_secs(1),
            ProviderPreference::SatelliteOnly,
            start,
        );
        assert_eq!(
            coordinator.observe_availability_at(
                ProviderChannel::Satellite,
                false,
                start + Duration::from_secs(1),
            ),
            Some(ProviderAction::Stop)
        );
        assert_eq!(coordinator.active(), None);
    }

    #[test]
    fn stale_satellite_fix_falls_back_after_signal_stops() {
        let start = Instant::now();
        let mut coordinator = LocationCoordinator::new();
        coordinator.configure_at(
            true,
            Duration::from_secs(1),
            ProviderPreference::Auto,
            start,
        );
        coordinator.observe_signal_at(ProviderChannel::Satellite, true, start);
        coordinator.observe_fix_at(ProviderChannel::Satellite, start + Duration::from_secs(10));
        assert_eq!(coordinator.tick_at(start + Duration::from_secs(14)), None);
        assert_eq!(
            coordinator.tick_at(start + Duration::from_secs(15)),
            Some(ProviderAction::Select(ProviderChannel::Network))
        );
    }

    #[test]
    fn auto_timeout_scales_with_reporting_interval() {
        let start = Instant::now();
        let mut coordinator = LocationCoordinator::new();
        coordinator.configure_at(
            true,
            Duration::from_secs(1),
            ProviderPreference::Auto,
            start,
        );
        coordinator.observe_signal_at(ProviderChannel::Satellite, false, start);
        assert_eq!(coordinator.tick_at(start + Duration::from_secs(4)), None);
        assert_eq!(
            coordinator.tick_at(start + Duration::from_secs(5)),
            Some(ProviderAction::Select(ProviderChannel::Network))
        );

        let mut coordinator = LocationCoordinator::new();
        coordinator.configure_at(
            true,
            Duration::from_secs(60),
            ProviderPreference::Auto,
            start,
        );
        coordinator.observe_signal_at(ProviderChannel::Satellite, false, start);
        assert_eq!(coordinator.tick_at(start + Duration::from_secs(9)), None);
        assert_eq!(
            coordinator.tick_at(start + Duration::from_secs(10)),
            Some(ProviderAction::Select(ProviderChannel::Network))
        );
    }
}
