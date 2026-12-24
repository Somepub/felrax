//! Power and resource monitor panel.

mod sampling;
mod views;

use crate::ui::{
    components::{
        PanelShell, UiIcon, UiTheme,
        tokens::{F8, FL, FM, S6, S12},
    },
    state::{Panel, UiStateHandle},
};
use crate::ui_runtime::UiRuntime;
use eframe::egui::{Layout, RichText, Ui};
use felrax_core::network::monitor::NetworkIngressSource;
use felrax_core::platform::activity_state;
use felrax_core::platform::location::LocationProviderKind;
use felrax_core::profile::LocationMode;
use felrax_core::{
    map::MapStateHandle,
    network::{
        monitor::{NetworkMonitor, NetworkTotals},
        protocol_worker::GroupMessageWorkerHandle,
    },
};
use parking_lot::Mutex;
use sampling::{
    BatteryCalibration, ProfilerSnapshot, ResourceSampler, calibration_estimate,
    update_battery_calibration,
};
use views::{card, show_resource_load, show_task_activity};
use web_time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub struct PowerProfilerPanel {
    menu_state: UiStateHandle,
    runtime: UiRuntime,
    monitor: NetworkMonitor,
    protocol_worker: GroupMessageWorkerHandle,
    map_state: MapStateHandle,
    resources: Mutex<ResourceSampler>,
    previous_network: Mutex<Option<(Instant, NetworkTotals)>>,
    network_rate_smoothed: Mutex<f64>,
    previous_protocol: Mutex<Option<(Instant, u64)>>,
    last_profiler_log: Mutex<Option<Instant>>,
    battery_calibrations: Mutex<[BatteryCalibration; 2]>,
    battery_calibration_key: Mutex<Option<(bool, u32, LocationMode, LocationProviderKind)>>,
}

impl PowerProfilerPanel {
    pub fn new(
        menu_state: UiStateHandle,
        runtime: UiRuntime,
        monitor: NetworkMonitor,
        protocol_worker: GroupMessageWorkerHandle,
        map_state: MapStateHandle,
    ) -> Self {
        Self {
            menu_state,
            runtime,
            monitor,
            protocol_worker,
            map_state,
            resources: Mutex::new(ResourceSampler::default()),
            previous_network: Mutex::new(None),
            network_rate_smoothed: Mutex::new(0.0),
            previous_protocol: Mutex::new(None),
            last_profiler_log: Mutex::new(None),
            battery_calibrations: Mutex::new([
                BatteryCalibration::default(),
                BatteryCalibration::default(),
            ]),
            battery_calibration_key: Mutex::new(None),
        }
    }

    pub fn show(&self, ui: &mut Ui) {
        if !self.menu_state.read().is_open(Panel::PowerProfiler) {
            return;
        }

        let snapshot = self.snapshot();
        self.maybe_log_snapshot(&snapshot);
        ui.ctx()
            .request_repaint_after(if snapshot.persistence_pending > 0 {
                Duration::from_millis(250)
            } else {
                Duration::from_secs(2)
            });
        let impact = impact_level(&snapshot);
        let response = PanelShell::new("power_profiler_panel")
            .title("Felrax Power Profiler")
            .icon(UiIcon::Pulse)
            .body_scroll(true)
            .show(ui, |ui, theme| {
                show_impact(ui, theme, impact, &snapshot);
                ui.add_space(S12);
                show_resource_load(ui, theme, &snapshot);
                ui.add_space(S12);
                show_task_activity(ui, theme, &snapshot);
            });

        if response.close_clicked {
            self.menu_state.write().close_panel(Panel::PowerProfiler);
        }
    }

    fn maybe_log_snapshot(&self, snapshot: &ProfilerSnapshot) {
        let mut last = self.last_profiler_log.lock();
        if last.is_some_and(|at| at.elapsed() < Duration::from_secs(60)) {
            return;
        }
        *last = Some(Instant::now());
        log::debug!(
            "Power profiler activity={} battery={:?}% drain={:?}%/h active={:?}%/h background={:?}%/h calibration_left={:?}s cpu={:?}% gpu={:?}% memory={:?}B network={}B/s location={} fix={} enabled={} satellites={}/{} interval={}s runtime={}ms wait={}ms runtime_q={} protocol={}ms protocol_q={} protocol_activity={:.0}% transport_events={} persistence_pending={} persistence_flush={}ms",
            snapshot.activity_state.label(),
            snapshot.resources.battery_percent,
            snapshot.measured_drain_per_hour,
            snapshot.active_drain_per_hour,
            snapshot.background_drain_per_hour,
            snapshot.battery_calibration_remaining_seconds,
            snapshot.resources.cpu_percent,
            snapshot.resources.gpu_percent,
            snapshot.resources.memory_bytes,
            snapshot.network_rate_bytes,
            snapshot.location.provider.label(),
            snapshot.location.state.label(),
            snapshot.location.provider_enabled,
            snapshot.location.satellites_visible,
            snapshot.location.satellites_used,
            snapshot.interval_seconds,
            snapshot.runtime_work_ms,
            snapshot.runtime_wait_ms,
            snapshot.runtime_queued_events,
            snapshot.protocol_work_ms,
            snapshot.protocol_queued,
            snapshot.protocol_activity_percent,
            snapshot.transport_events,
            snapshot.persistence_pending,
            snapshot.persistence_last_flush_ms,
        );
    }

    fn snapshot(&self) -> ProfilerSnapshot {
        let totals = self.monitor.snapshot().totals;
        let now = Instant::now();
        let mut previous = self.previous_network.lock();
        let raw_network_rate_bytes = previous
            .take()
            .map(|(at, old)| {
                let seconds = at.elapsed().as_secs_f64().max(0.1);
                let bytes = totals.total_bytes().saturating_sub(old.total_bytes());
                (bytes as f64 / seconds) as u64
            })
            .unwrap_or_default();
        *previous = Some((now, totals));
        let network_rate_bytes = {
            let mut smoothed = self.network_rate_smoothed.lock();
            if raw_network_rate_bytes == 0 {
                *smoothed *= 0.35;
            } else {
                *smoothed = *smoothed * 0.55 + raw_network_rate_bytes as f64 * 0.45;
            }
            if *smoothed < 1.5 {
                *smoothed = 0.0;
            }
            (*smoothed).round() as u64
        };

        let profile = self.runtime.profile();
        let profile = profile.read();
        let location_enabled = profile.settings.location_enabled;
        let interval_seconds = profile.settings.location_interval_seconds();
        let location_mode = profile.settings.location_mode;
        drop(profile);

        let state = self.map_state.read();
        let location = state.location_status.read().clone();
        drop(state);

        let calibration_key = (
            location_enabled,
            interval_seconds,
            location_mode,
            location.provider,
        );
        let mut previous_calibration_key = self.battery_calibration_key.lock();
        if previous_calibration_key.is_some_and(|previous| previous != calibration_key) {
            *self.battery_calibrations.lock() =
                [BatteryCalibration::default(), BatteryCalibration::default()];
        }
        *previous_calibration_key = Some(calibration_key);

        let runtime = self.runtime.snapshot();
        let worker = self.protocol_worker.snapshot();
        let now_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64;
        let cutoff_ms = now_ms.saturating_sub(2_000);
        let transport_events = self
            .monitor
            .snapshot()
            .events
            .iter()
            .filter(|event| event.observed_at_ms >= cutoff_ms)
            .filter(|event| event.source == NetworkIngressSource::Stream)
            .count();
        let (protocol_activity_percent, protocol_recent) = {
            let mut previous = self.previous_protocol.lock();
            let base = (worker.last_work_ms.min(500) as f32 / 500.0 * 100.0).clamp(0.0, 100.0);
            if worker.queued > 0 {
                *previous = Some((now, worker.processed));
                (100.0, true)
            } else if let Some((last_at, processed)) = *previous {
                if processed != worker.processed {
                    *previous = Some((now, worker.processed));
                    (base, true)
                } else {
                    let age = last_at.elapsed().as_secs_f32();
                    ((base * (1.0 - age / 3.0).max(0.0)).min(100.0), false)
                }
            } else {
                *previous = Some((now, worker.processed));
                (0.0, false)
            }
        };
        let resources = self.resources.lock().sample();
        let activity_state = activity_state();
        let (_calibration_measured_drain, battery_calibration_remaining_seconds) =
            resources.battery_percent.map_or((None, None), |level| {
                let mut calibrations = self.battery_calibrations.lock();
                let peak = calibrations
                    .iter()
                    .flat_map(|calibration| calibration.history.iter().map(|(_, value)| *value))
                    .max();
                if peak.is_some_and(|value| level > value.saturating_add(1)) {
                    *calibrations = [BatteryCalibration::default(), BatteryCalibration::default()];
                }
                update_battery_calibration(&mut calibrations[activity_state.index()], level)
            });
        let calibrations = self.battery_calibrations.lock();
        let raw_active_drain_per_hour = calibrations[0].measured_rate;
        let raw_background_drain_per_hour = calibrations[1].measured_rate;
        let active_drain_per_hour = reported_drain(
            raw_active_drain_per_hour,
            location.provider,
            interval_seconds,
            false,
        );
        let background_drain_per_hour = reported_drain(
            raw_background_drain_per_hour,
            location.provider,
            interval_seconds,
            true,
        )
        .map(|rate| active_drain_per_hour.map_or(rate, |active| rate.min(active)));
        let measured_drain_per_hour = match activity_state.index() {
            0 => active_drain_per_hour,
            _ => background_drain_per_hour,
        };
        let raw_current_drain = match activity_state.index() {
            0 => raw_active_drain_per_hour,
            _ => raw_background_drain_per_hour,
        };
        let drain_floor_applied = match (raw_current_drain, measured_drain_per_hour) {
            (Some(raw), Some(reported)) => reported > raw + f32::EPSILON,
            (None, Some(_)) => android_gnss_drain_floor(
                location.provider,
                interval_seconds,
                activity_state.index() != 0,
            )
            .is_some(),
            _ => false,
        };
        ProfilerSnapshot {
            resources,
            measured_drain_per_hour,
            drain_floor_applied,
            active_drain_per_hour,
            background_drain_per_hour,
            battery_calibration_remaining_seconds,
            activity_state,
            network_rate_bytes,
            location,
            runtime_work_ms: runtime.last_work_ms,
            runtime_wait_ms: runtime.last_wait_ms,
            protocol_work_ms: if protocol_recent {
                worker.last_work_ms.min(500)
            } else {
                0
            },
            protocol_queued: worker.queued,
            runtime_queued_events: runtime.queued_events,
            persistence_pending: runtime.persistence_pending,
            persistence_last_flush_ms: runtime.persistence_last_flush_ms,
            location_enabled,
            interval_seconds,
            protocol_activity_percent,
            transport_events,
        }
    }
}

#[derive(Clone, Copy)]
enum ImpactLevel {
    Low,
    Moderate,
    High,
}

fn impact_level(snapshot: &ProfilerSnapshot) -> ImpactLevel {
    if !snapshot.location_enabled {
        return ImpactLevel::Low;
    }
    if let Some(rate) = snapshot.measured_drain_per_hour {
        return if rate >= 20.0 {
            ImpactLevel::High
        } else if rate >= 10.0 {
            ImpactLevel::Moderate
        } else {
            ImpactLevel::Low
        };
    }
    match snapshot.interval_seconds {
        0..=30 => ImpactLevel::High,
        31..=60 => ImpactLevel::Moderate,
        _ => ImpactLevel::Low,
    }
}

fn show_impact(ui: &mut Ui, theme: UiTheme, level: ImpactLevel, snapshot: &ProfilerSnapshot) {
    card(ui, theme, |ui| {
        let drain = match snapshot.measured_drain_per_hour {
            Some(rate) if snapshot.drain_floor_applied => format!("~{rate:.1}% /h"),
            Some(rate) => format!("{rate:.1}% /h"),
            None if snapshot.resources.battery_percent.is_some() => {
                format!("~{:.1}% /h", calibration_estimate(snapshot))
            }
            None => "N/A".to_owned(),
        };
        let calibration = match snapshot.measured_drain_per_hour {
            Some(_) if snapshot.battery_calibration_remaining_seconds.is_some() => {
                snapshot.battery_calibration_remaining_seconds.map_or_else(
                    || "CALIBRATION".to_owned(),
                    |seconds| {
                        if seconds == 0 {
                            "CALIBRATION · NO CHANGE".to_owned()
                        } else {
                            format!("CALIBRATION · ~{} MIN LEFT", seconds.div_ceil(60))
                        }
                    },
                )
            }
            Some(_) if snapshot.drain_floor_applied => "CALIBRATION FLOOR".to_owned(),
            Some(_) => "MEASURED DRAIN".to_owned(),
            None if snapshot.resources.battery_percent.is_some() => {
                snapshot.battery_calibration_remaining_seconds.map_or_else(
                    || "CALIBRATION".to_owned(),
                    |seconds| {
                        if seconds == 0 {
                            "CALIBRATION · NO CHANGE".to_owned()
                        } else {
                            format!("CALIBRATION · ~{} MIN LEFT", seconds.div_ceil(60))
                        }
                    },
                )
            }
            None => "BATTERY N/A".to_owned(),
        };
        let active = activity_drain_label(snapshot, snapshot.active_drain_per_hour, true);
        let background = activity_drain_label(snapshot, snapshot.background_drain_per_hour, false);
        ui.columns(2, |columns| {
            columns[0].vertical(|ui| {
                ui.label(
                    RichText::new("ESTIMATED IMPACT")
                        .size(F8)
                        .strong()
                        .color(theme.text_muted),
                );
                ui.add_space(S6);
                let (label, color) = match level {
                    ImpactLevel::Low => ("Low", theme.accent_green),
                    ImpactLevel::Moderate => ("Moderate", theme.primary),
                    ImpactLevel::High => ("High", theme.danger),
                };
                ui.horizontal(|ui| {
                    ui.label(RichText::new(label).size(FL).strong().color(color));
                    if matches!(level, ImpactLevel::High) {
                        ui.label(UiIcon::Alert.rich_text().size(FM).color(theme.danger));
                    }
                });
            });
            columns[1].with_layout(Layout::top_down(eframe::egui::Align::RIGHT), |ui| {
                ui.set_width(ui.available_width());
                ui.label(
                    RichText::new("DEVICE DRAIN")
                        .size(F8)
                        .strong()
                        .color(theme.text_muted),
                );
                ui.label(RichText::new(drain).size(FM).strong().color(theme.text));
                ui.label(
                    RichText::new(calibration)
                        .size(F8)
                        .strong()
                        .color(theme.text_muted),
                );
                ui.label(
                    RichText::new(format!("Active {active}"))
                        .size(F8)
                        .color(theme.text_muted),
                );
                ui.label(
                    RichText::new(format!("Background {background}"))
                        .size(F8)
                        .color(theme.text_muted),
                );
            });
        });
    });
}

fn activity_drain_label(
    snapshot: &ProfilerSnapshot,
    measured_rate: Option<f32>,
    active: bool,
) -> String {
    if let Some(rate) = measured_rate {
        let modeled = android_gnss_drain_floor(
            snapshot.location.provider,
            snapshot.interval_seconds,
            !active,
        )
        .is_some_and(|floor| rate <= floor + f32::EPSILON);
        return if modeled {
            format!("~{rate:.1}%/h")
        } else {
            format!("{rate:.1}%/h")
        };
    }
    if snapshot.resources.battery_percent.is_none() {
        return "N/A".to_owned();
    }
    let estimate = calibration_estimate(snapshot)
        * if active {
            1.0
        } else if cfg!(target_os = "android") {
            0.75
        } else {
            0.85
        };
    format!("~{estimate:.1}%/h")
}

fn reported_drain(
    measured_rate: Option<f32>,
    provider: LocationProviderKind,
    interval_seconds: u32,
    background: bool,
) -> Option<f32> {
    let floor = android_gnss_drain_floor(provider, interval_seconds, background);
    match (measured_rate, floor) {
        (Some(measured), Some(floor)) => Some(measured.max(floor)),
        (Some(measured), None) => Some(measured),
        (None, floor) => floor,
    }
}

#[cfg(target_os = "android")]
fn android_gnss_drain_floor(
    provider: LocationProviderKind,
    interval_seconds: u32,
    background: bool,
) -> Option<f32> {
    if provider != LocationProviderKind::AndroidGps {
        return None;
    }
    let active_floor: f32 = match interval_seconds {
        0..=1 => 22.0,
        2..=30 => 20.0,
        31..=60 => 18.0,
        61..=300 => 10.0,
        301..=600 => 7.0,
        _ => 5.0,
    };
    Some(if background {
        (active_floor - 3.0).max(4.0)
    } else {
        active_floor
    })
}

#[cfg(not(target_os = "android"))]
fn android_gnss_drain_floor(
    _provider: LocationProviderKind,
    _interval_seconds: u32,
    _background: bool,
) -> Option<f32> {
    None
}
