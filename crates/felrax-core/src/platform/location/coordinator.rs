//! Select satellite/network provider channels using fix age and signal stability.
//! Automatic fallback and recovery use local monotonic time. Explicit provider
//! preferences do not inherit every automatic fallback transition.

use web_time::{Duration, Instant};

const SATELLITE_RECOVERY_STABILITY: Duration = Duration::from_secs(2);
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
    satellite_signal: bool,
    satellite_signal_since: Instant,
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
            satellite_signal: false,
            satellite_signal_since: now,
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
        self.enabled = enabled;
        self.preference = preference;
        let satellite_timeout = satellite_timeout_for(interval);
        if self.active == Some(ProviderChannel::Satellite)
            && self.satellite_timeout != satellite_timeout
        {
            self.satellite_signal = false;
            self.satellite_signal_since = now;
        }
        self.satellite_timeout = satellite_timeout;
        if !enabled {
            self.active = None;
            self.last_fix = None;
            return Some(ProviderAction::Stop);
        }
        let target = self.preferred_provider();
        self.select_at(target, now)
    }

    pub fn stop(&mut self) {
        self.enabled = false;
        self.active = None;
        self.last_fix = None;
    }

    pub fn observe_fix(&mut self, provider: ProviderChannel) {
        self.observe_fix_at(provider, Instant::now());
    }

    pub fn observe_fix_age(&mut self, provider: ProviderChannel, age: Duration) {
        let now = Instant::now();
        self.set_available(provider, true);
        if provider == ProviderChannel::Satellite {
            self.satellite_signal = true;
            self.satellite_signal_since = now;
        }
        if self.active.is_none() {
            self.active = Some(provider);
            self.active_since = now;
        }
        if self.active == Some(provider) {
            self.last_fix = now.checked_sub(age);
        }
    }

    pub fn observe_fix_at(&mut self, provider: ProviderChannel, now: Instant) {
        self.set_available(provider, true);
        if provider == ProviderChannel::Satellite {
            self.satellite_signal = true;
            self.satellite_signal_since = now;
        }
        if self.active.is_none() {
            self.active = Some(provider);
            self.active_since = now;
        }
        if self.active == Some(provider) {
            self.last_fix = Some(now);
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

    pub fn observe_signal_at(&mut self, provider: ProviderChannel, available: bool, now: Instant) {
        if provider != ProviderChannel::Satellite || self.satellite_signal == available {
            return;
        }
        self.satellite_signal = available;
        self.satellite_signal_since = now;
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
                let fix_reference = self.last_fix.unwrap_or(self.active_since);
                let fix_stale = now.duration_since(fix_reference) >= self.satellite_timeout;
                let signal_missing = !self.satellite_signal
                    && now.duration_since(self.satellite_signal_since) >= self.satellite_timeout;
                if (signal_missing || (self.last_fix.is_some() && fix_stale))
                    && self.network_available
                {
                    return self.select_at(Some(ProviderChannel::Network), now);
                }
            }
            Some(ProviderChannel::Network)
                if self.satellite_available
                    && self.satellite_signal
                    && now.duration_since(self.satellite_signal_since)
                        >= SATELLITE_RECOVERY_STABILITY =>
            {
                // Require a stable satellite signal before switching back, so
                // intermittent acquisition does not repeatedly restart providers.
                return self.select_at(Some(ProviderChannel::Satellite), now);
            }
            None => return self.select_at(self.preferred_provider(), now),
            _ => {}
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
        if matches!(
            provider,
            Some(ProviderChannel::Satellite | ProviderChannel::Network)
        ) {
            self.satellite_signal = false;
            self.satellite_signal_since = now;
        }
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
            ProviderChannel::Satellite => self.satellite_available = available,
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
    fn auto_falls_back_quickly_and_recovers_when_satellite_signal_returns() {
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
        assert_eq!(coordinator.tick_at(start + Duration::from_secs(11)), None);
        assert_eq!(
            coordinator.tick_at(start + Duration::from_secs(12)),
            Some(ProviderAction::Select(ProviderChannel::Satellite))
        );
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
