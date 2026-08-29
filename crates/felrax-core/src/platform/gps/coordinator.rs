use web_time::{Duration, Instant};

const SATELLITE_FIX_TIMEOUT: Duration = Duration::from_secs(15);
const SATELLITE_RETRY: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProviderPreference {
    Auto,
    SatelliteOnly,
    NetworkOnly,
}

impl ProviderPreference {
    pub fn from_source(source: i32) -> Self {
        match source {
            1 => Self::SatelliteOnly,
            2 => Self::NetworkOnly,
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
    network_available: bool,
    active_since: Instant,
    last_fix: Option<Instant>,
    retry_satellite_at: Instant,
}

impl LocationCoordinator {
    pub fn new() -> Self {
        let now = Instant::now();
        Self {
            enabled: false,
            preference: ProviderPreference::Auto,
            active: None,
            satellite_available: true,
            network_available: true,
            active_since: now,
            last_fix: None,
            retry_satellite_at: now,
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
        _interval: Duration,
        preference: ProviderPreference,
        now: Instant,
    ) -> Option<ProviderAction> {
        self.enabled = enabled;
        self.preference = preference;
        if !enabled {
            self.active = None;
            self.last_fix = None;
            return Some(ProviderAction::Stop);
        }
        let target = self.preferred_provider();
        self.select_at(target, now)
    }

    pub fn observe_fix(&mut self, provider: ProviderChannel) {
        self.observe_fix_at(provider, Instant::now());
    }

    pub fn observe_fix_age(&mut self, provider: ProviderChannel, age: Duration) {
        let now = Instant::now();
        self.set_available(provider, true);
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

    pub fn tick(&mut self) -> Option<ProviderAction> {
        self.tick_at(Instant::now())
    }

    pub fn tick_at(&mut self, now: Instant) -> Option<ProviderAction> {
        if !self.enabled || self.preference != ProviderPreference::Auto {
            return None;
        }
        match self.active {
            Some(ProviderChannel::Satellite) => {
                let last_activity = self.last_fix.unwrap_or(self.active_since);
                if now.duration_since(last_activity) > SATELLITE_FIX_TIMEOUT
                    && self.network_available
                {
                    self.retry_satellite_at = now + SATELLITE_RETRY;
                    return self.select_at(Some(ProviderChannel::Network), now);
                }
            }
            Some(ProviderChannel::Network)
                if self.satellite_available && now >= self.retry_satellite_at =>
            {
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

impl Default for LocationCoordinator {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auto_falls_back_and_retries_satellite() {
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
        assert_eq!(
            coordinator.tick_at(start + Duration::from_secs(16)),
            Some(ProviderAction::Select(ProviderChannel::Network))
        );
        assert_eq!(coordinator.tick_at(start + Duration::from_secs(45)), None);
        assert_eq!(
            coordinator.tick_at(start + Duration::from_secs(46)),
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
    fn fix_extends_satellite_deadline() {
        let start = Instant::now();
        let mut coordinator = LocationCoordinator::new();
        coordinator.configure_at(
            true,
            Duration::from_secs(1),
            ProviderPreference::Auto,
            start,
        );
        coordinator.observe_fix_at(ProviderChannel::Satellite, start + Duration::from_secs(10));
        assert_eq!(coordinator.tick_at(start + Duration::from_secs(25)), None);
        assert_eq!(
            coordinator.tick_at(start + Duration::from_secs(26)),
            Some(ProviderAction::Select(ProviderChannel::Network))
        );
    }
}
