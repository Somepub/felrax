use crate::ui::{
    components::{ComponentIcons, PanelShell, UiIcon, UiTheme, tokens::*},
    state::{Panel, UiStateHandle},
};
use crate::ui_runtime::UiRuntime;
use eframe::egui::{Color32, Frame, Layout, Margin, RichText, Stroke, Ui, Vec2, vec2};
use felrax_core::{
    map::MapStateHandle,
    network::{
        monitor::{NetworkMonitor, NetworkTotals},
        protocol_worker::GroupMessageWorkerHandle,
    },
    platform::gps::LocationStatus,
};
use parking_lot::Mutex;
use std::collections::VecDeque;
use web_time::{Duration, Instant, SystemTime, UNIX_EPOCH};

#[cfg(not(target_arch = "wasm32"))]
use sysinfo::{Pid, ProcessesToUpdate, System};

const SAMPLE_INTERVAL: Duration = Duration::from_secs(2);

#[derive(Clone, Copy, Default)]
struct ResourceSample {
    cpu_percent: Option<f32>,
    gpu_percent: Option<f32>,
    memory_bytes: Option<u64>,
    battery_percent: Option<u8>,
}

#[cfg(not(target_arch = "wasm32"))]
struct ResourceSampler {
    system: System,
    pid: Pid,
    #[cfg(target_os = "android")]
    process_cpu_sample: Option<(Instant, u64)>,
    last_sample: Instant,
    last_battery_sample: Instant,
    sample: ResourceSample,
}

#[cfg(target_arch = "wasm32")]
struct ResourceSampler {
    last_sample: Instant,
    last_battery_sample: Instant,
    sample: ResourceSample,
}

#[cfg(target_arch = "wasm32")]
fn native_power_sample() -> ResourceSample {
    use wasm_bindgen::{JsCast, JsValue};
    let global = js_sys::global();
    let function = js_sys::Reflect::get(&global, &JsValue::from_str("__felraxPowerSnapshot"))
        .ok()
        .and_then(|value| value.dyn_into::<js_sys::Function>().ok());
    let Some(function) = function else {
        return ResourceSample::default();
    };
    let value = function.call0(&JsValue::NULL).ok().unwrap_or(JsValue::NULL);
    let number = |name: &str| {
        js_sys::Reflect::get(&value, &JsValue::from_str(name))
            .ok()
            .and_then(|value| value.as_f64())
    };
    ResourceSample {
        cpu_percent: number("cpuPercent").map(|value| value.clamp(0.0, 100.0) as f32),
        gpu_percent: number("gpuPercent").map(|value| value.clamp(0.0, 100.0) as f32),
        memory_bytes: number("memoryBytes").map(|value| value.max(0.0) as u64),
        battery_percent: number("batteryPercent").map(|value| value.clamp(0.0, 100.0) as u8),
    }
}

const BATTERY_SAMPLE_INTERVAL: Duration = Duration::from_secs(5);
const BATTERY_CALIBRATION_SECONDS: u64 = 5 * 60;

#[derive(Default)]
struct BatteryCalibration {
    history: VecDeque<(Instant, u8)>,
    measured_rate: Option<f32>,
    started_at: Option<Instant>,
}

#[cfg(target_os = "android")]
fn process_cpu_time_nanos() -> Option<u64> {
    let mut timespec = std::mem::MaybeUninit::<libc::timespec>::uninit();
    let result =
        unsafe { libc::clock_gettime(libc::CLOCK_PROCESS_CPUTIME_ID, timespec.as_mut_ptr()) };
    if result != 0 {
        return None;
    }
    let timespec = unsafe { timespec.assume_init() };
    (timespec.tv_sec as u64)
        .checked_mul(1_000_000_000)?
        .checked_add(timespec.tv_nsec as u64)
}

#[cfg(target_os = "android")]
fn process_cpu_percent(previous: &mut Option<(Instant, u64)>) -> Option<f32> {
    let now = Instant::now();
    let cpu_nanos = process_cpu_time_nanos()?;
    let result = previous.as_ref().and_then(|(old_wall, old_cpu)| {
        let wall_seconds = now.duration_since(*old_wall).as_secs_f64();
        let cpu_seconds = cpu_nanos.saturating_sub(*old_cpu) as f64 / 1_000_000_000.0;
        if wall_seconds <= 0.0 {
            return None;
        }
        let cores = std::thread::available_parallelism()
            .map(|value| value.get())
            .unwrap_or(1) as f64;
        Some((cpu_seconds / wall_seconds * 100.0 / cores).clamp(0.0, 100.0) as f32)
    });
    *previous = Some((now, cpu_nanos));
    result
}

impl Default for ResourceSampler {
    fn default() -> Self {
        Self {
            #[cfg(not(target_arch = "wasm32"))]
            system: System::new(),
            #[cfg(not(target_arch = "wasm32"))]
            pid: Pid::from_u32(std::process::id()),
            #[cfg(target_os = "android")]
            process_cpu_sample: None,
            last_sample: Instant::now()
                .checked_sub(SAMPLE_INTERVAL)
                .unwrap_or_else(Instant::now),
            last_battery_sample: Instant::now()
                .checked_sub(BATTERY_SAMPLE_INTERVAL)
                .unwrap_or_else(Instant::now),
            sample: ResourceSample::default(),
        }
    }
}

impl ResourceSampler {
    fn sample(&mut self) -> ResourceSample {
        if self.last_sample.elapsed() < SAMPLE_INTERVAL {
            return self.sample;
        }
        self.last_sample = Instant::now();

        #[cfg(target_arch = "wasm32")]
        {
            let native = native_power_sample();
            if native.cpu_percent.is_some() {
                self.sample.cpu_percent = native.cpu_percent;
            }
            if native.gpu_percent.is_some() {
                self.sample.gpu_percent = native.gpu_percent;
            }
            if native.memory_bytes.is_some() {
                self.sample.memory_bytes = native.memory_bytes;
            }
            if native.battery_percent.is_some() {
                self.sample.battery_percent = native.battery_percent;
            }
        }

        if self.last_battery_sample.elapsed() >= BATTERY_SAMPLE_INTERVAL {
            self.last_battery_sample = Instant::now();
            if let Some(value) = felrax_core::platform::battery_percent() {
                self.sample.battery_percent = Some(value);
            }
        }

        #[cfg(target_os = "android")]
        {
            self.sample.gpu_percent = None;
            self.system.refresh_memory();
            self.system
                .refresh_processes(ProcessesToUpdate::Some(&[self.pid]), false);
            self.sample.cpu_percent = process_cpu_percent(&mut self.process_cpu_sample);
            self.sample.memory_bytes = self
                .system
                .process(self.pid)
                .map(|process| process.memory());
        }

        #[cfg(all(not(target_os = "android"), not(target_arch = "wasm32")))]
        {
            self.sample.gpu_percent = felrax_core::platform::gpu_percent();
            self.system.refresh_cpu_usage();
            self.system.refresh_memory();
            self.system
                .refresh_processes(ProcessesToUpdate::Some(&[self.pid]), false);
            let logical_cpus = self.system.cpus().len().max(1) as f32;
            self.sample.cpu_percent = self
                .system
                .process(self.pid)
                .map(|process| (process.cpu_usage() / logical_cpus).clamp(0.0, 100.0));
            self.sample.memory_bytes = self
                .system
                .process(self.pid)
                .map(|process| process.memory());
        }

        self.sample
    }
}

#[derive(Clone)]
struct ProfilerSnapshot {
    resources: ResourceSample,
    measured_drain_per_hour: Option<f32>,
    drain_floor_applied: bool,
    active_drain_per_hour: Option<f32>,
    background_drain_per_hour: Option<f32>,
    battery_calibration_remaining_seconds: Option<u64>,
    activity_state: felrax_core::platform::PowerActivityState,
    network_rate_bytes: u64,
    location: LocationStatus,
    runtime_work_ms: u64,
    runtime_wait_ms: u64,
    protocol_work_ms: u64,
    protocol_queued: usize,
    runtime_queued_events: usize,
    persistence_pending: usize,
    persistence_last_flush_ms: u64,
    location_enabled: bool,
    interval_seconds: u32,
    protocol_activity_percent: f32,
    transport_events: usize,
}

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
    battery_calibration_key: Mutex<
        Option<(
            bool,
            u32,
            felrax_core::profile::LocationMode,
            felrax_core::platform::gps::LocationProviderKind,
        )>,
    >,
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
            .filter(|event| {
                event.source == felrax_core::network::monitor::NetworkIngressSource::Stream
            })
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
        let activity_state = felrax_core::platform::activity_state();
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
    provider: felrax_core::platform::gps::LocationProviderKind,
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
    provider: felrax_core::platform::gps::LocationProviderKind,
    interval_seconds: u32,
    background: bool,
) -> Option<f32> {
    if provider != felrax_core::platform::gps::LocationProviderKind::AndroidGps {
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
    _provider: felrax_core::platform::gps::LocationProviderKind,
    _interval_seconds: u32,
    _background: bool,
) -> Option<f32> {
    None
}

fn show_resource_load(ui: &mut Ui, theme: UiTheme, snapshot: &ProfilerSnapshot) {
    section_card(ui, theme, UiIcon::Pulse, "Resource load", |ui| {
        let cpu = snapshot
            .resources
            .cpu_percent
            .map(|value| value.clamp(0.0, 100.0));
        let memory = snapshot.resources.memory_bytes;
        let memory_cap = if felrax_core::platform::ui_profile::compact_ui() {
            1.5 * 1024.0 * 1024.0 * 1024.0
        } else {
            2.0 * 1024.0 * 1024.0 * 1024.0
        };
        let network =
            (snapshot.network_rate_bytes as f32 / 1024.0 / 1024.0 * 100.0).clamp(0.0, 100.0);
        let location = if snapshot.location_enabled && snapshot.location.provider_enabled {
            match snapshot.interval_seconds {
                0..=1 => 100.0,
                2..=30 => 80.0,
                31..=60 => 60.0,
                61..=300 => 35.0,
                301..=600 => 20.0,
                _ => 10.0,
            }
        } else {
            0.0
        };
        resource_row(
            ui,
            theme,
            "CPU",
            cpu,
            cpu.map_or_else(|| "N/A".to_owned(), |value| format!("{value:.0}%")),
            theme.primary,
        );
        resource_row(
            ui,
            theme,
            "GPU",
            snapshot
                .resources
                .gpu_percent
                .map(|value| value.clamp(0.0, 100.0)),
            snapshot
                .resources
                .gpu_percent
                .map_or_else(|| "N/A".to_owned(), |value| format!("{value:.0}%")),
            theme.primary,
        );
        resource_row(
            ui,
            theme,
            "Memory",
            memory.map(|value| (value as f32 / memory_cap * 100.0).clamp(0.0, 100.0)),
            memory.map_or_else(|| "N/A".to_owned(), format_memory),
            theme.accent_green,
        );
        resource_row(
            ui,
            theme,
            "Network",
            Some(network),
            format_rate(snapshot.network_rate_bytes),
            theme.accent_green,
        );
        resource_row(
            ui,
            theme,
            "Location",
            Some(location),
            if location > 0.0 {
                snapshot.location.provider.label().to_owned()
            } else {
                "PAUSED".to_owned()
            },
            theme.primary,
        );
    });
}

fn show_task_activity(ui: &mut Ui, theme: UiTheme, snapshot: &ProfilerSnapshot) {
    section_card(ui, theme, UiIcon::Stack, "Task activity", |ui| {
        let runtime = (snapshot.runtime_work_ms as f32 / 16.0 * 100.0).clamp(0.0, 100.0);
        let transport = (snapshot.transport_events as f32 / 8.0 * 100.0).clamp(0.0, 100.0);
        let runtime_queue =
            (snapshot.runtime_queued_events as f32 / 32.0 * 100.0).clamp(0.0, 100.0);
        let persistence = (snapshot.persistence_pending as f32 / 32.0 * 100.0).clamp(0.0, 100.0);
        task_row(
            ui,
            theme,
            "map-render",
            runtime,
            format!(
                "{} ms · wait {} ms",
                snapshot.runtime_work_ms, snapshot.runtime_wait_ms
            ),
        );
        task_row(
            ui,
            theme,
            "group protocol",
            snapshot.protocol_activity_percent,
            format!(
                "{} ms · q{}",
                snapshot.protocol_work_ms, snapshot.protocol_queued
            ),
        );
        task_row(
            ui,
            theme,
            "transport",
            transport,
            format!(
                "{} events · {}",
                snapshot.transport_events,
                format_rate(snapshot.network_rate_bytes)
            ),
        );
        task_row(
            ui,
            theme,
            "runtime queue",
            runtime_queue,
            format!("{} pending", snapshot.runtime_queued_events),
        );
        task_row(
            ui,
            theme,
            "persistence",
            persistence,
            format!(
                "{} pending · {}",
                snapshot.persistence_pending,
                if snapshot.persistence_pending == 0 {
                    "0 ms".to_owned()
                } else {
                    format!("{} ms", snapshot.persistence_last_flush_ms)
                }
            ),
        );
    });
}

fn card(ui: &mut Ui, theme: UiTheme, add: impl FnOnce(&mut Ui)) {
    let margin = if felrax_core::platform::ui_profile::compact_ui() {
        10.0
    } else {
        16.0
    };
    let content_width = (ui.available_width() - margin * 2.0).max(0.0);
    Frame::new()
        .fill(theme.card)
        .stroke(Stroke::new(SW, theme.border))
        .corner_radius(R10)
        .inner_margin(Margin::same(margin as i8))
        .show(ui, |ui| {
            ui.set_min_width(content_width);
            ui.set_max_width(content_width);
            add(ui);
        });
}

fn section_card(ui: &mut Ui, theme: UiTheme, icon: UiIcon, title: &str, add: impl FnOnce(&mut Ui)) {
    card(ui, theme, |ui| {
        ui.horizontal(|ui| {
            ComponentIcons::paint(
                ui,
                ui.cursor().left_center(),
                icon,
                theme.text_muted,
                SECTION_ICON,
            );
            ui.add_space(S22);
            ui.label(RichText::new(title).size(FS).strong().color(theme.text));
        });
        ui.add_space(S10);
        add(ui);
    });
}

fn resource_row(
    ui: &mut Ui,
    theme: UiTheme,
    label: &str,
    value: Option<f32>,
    text: String,
    _base_color: eframe::egui::Color32,
) {
    let compact = felrax_core::platform::ui_profile::compact_ui();
    let label_width = if compact { 62.0 } else { 78.0 };
    let value_width = if compact { 76.0 } else { 92.0 };
    let row_width = ui.available_width().max(0.0);
    ui.allocate_ui_with_layout(
        Vec2::new(row_width, 20.0),
        Layout::left_to_right(eframe::egui::Align::Center),
        |ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            ui.add_sized(
                Vec2::new(label_width, 20.0),
                eframe::egui::Label::new(RichText::new(label).size(FS).color(theme.text_muted))
                    .truncate(),
            );
            let width = (row_width - label_width - value_width - 8.0).max(8.0);
            let (rect, _) = ui.allocate_exact_size(vec2(width, 6.0), eframe::egui::Sense::hover());
            ui.painter().rect_filled(rect, 3.0, theme.secondary);
            if let Some(value) = value {
                ui.painter().rect_filled(
                    eframe::egui::Rect::from_min_size(
                        rect.min,
                        vec2(rect.width() * (value / 100.0), rect.height()),
                    ),
                    3.0,
                    progress_color(theme, value),
                );
            }
            ui.add_sized(
                Vec2::new(value_width, 20.0),
                eframe::egui::Label::new(RichText::new(text).size(F9).strong().color(theme.text))
                    .truncate(),
            );
        },
    );
}

fn task_row(ui: &mut Ui, theme: UiTheme, label: &str, value: f32, text: String) {
    let compact = felrax_core::platform::ui_profile::compact_ui();
    let label_width = if compact { 70.0 } else { 92.0 };
    let value_width = if compact { 78.0 } else { 100.0 };
    let row_width = ui.available_width().max(0.0);
    ui.allocate_ui_with_layout(
        Vec2::new(row_width, 20.0),
        Layout::left_to_right(eframe::egui::Align::Center),
        |ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            ui.add_sized(
                Vec2::new(label_width, 20.0),
                eframe::egui::Label::new(RichText::new(label).size(FMONO).color(theme.text_muted))
                    .truncate(),
            );
            let width = (row_width - label_width - value_width - 8.0).max(8.0);
            let (rect, _) = ui.allocate_exact_size(vec2(width, 5.0), eframe::egui::Sense::hover());
            ui.painter().rect_filled(rect, 3.0, theme.secondary);
            ui.painter().rect_filled(
                eframe::egui::Rect::from_min_size(
                    rect.min,
                    vec2(rect.width() * (value / 100.0), rect.height()),
                ),
                3.0,
                progress_color(theme, value),
            );
            ui.add_sized(
                Vec2::new(value_width, 20.0),
                eframe::egui::Label::new(RichText::new(text).size(F9).strong().color(theme.text))
                    .truncate(),
            );
        },
    );
}

fn progress_color(theme: UiTheme, value: f32) -> Color32 {
    if value >= 75.0 {
        theme.danger
    } else if value >= 50.0 {
        Color32::from_rgb(245, 190, 60)
    } else {
        theme.accent_green
    }
}

fn format_memory(bytes: u64) -> String {
    if bytes >= 1024 * 1024 {
        format!("{} MB", bytes / (1024 * 1024))
    } else {
        format!("{} KB", bytes / 1024)
    }
}

fn format_rate(bytes: u64) -> String {
    if bytes >= 1024 * 1024 {
        format!("{:.1} MB/s", bytes as f64 / 1024.0 / 1024.0)
    } else if bytes >= 1024 {
        format!("{:.1} KB/s", bytes as f64 / 1024.0)
    } else {
        format!("{} B/s", bytes)
    }
}

fn update_battery_calibration(
    calibration: &mut BatteryCalibration,
    level: u8,
) -> (Option<f32>, Option<u64>) {
    let now = Instant::now();
    let previous_level = calibration.history.back().map(|(_, value)| *value);
    let peak = calibration.history.iter().map(|(_, value)| *value).max();
    if peak.is_some_and(|value| level > value.saturating_add(1)) {
        calibration.history.clear();
        calibration.measured_rate = None;
        calibration.started_at = None;
    }
    calibration.history.push_back((now, level));
    while calibration
        .history
        .front()
        .is_some_and(|(observed_at, _)| observed_at.elapsed() > Duration::from_secs(20 * 60))
    {
        calibration.history.pop_front();
    }
    let started_at = *calibration.started_at.get_or_insert(now);
    let peak = calibration
        .history
        .iter()
        .map(|(_, value)| *value)
        .max()
        .unwrap_or(level);
    let elapsed_seconds = started_at.elapsed().as_secs();
    let consumed = peak.saturating_sub(level);
    let level_dropped = previous_level.is_some_and(|previous| level < previous);
    if elapsed_seconds >= BATTERY_CALIBRATION_SECONDS
        && consumed > 0
        && (calibration.measured_rate.is_none() || level_dropped)
    {
        let elapsed_hours = (elapsed_seconds as f32 / 3_600.0).max(f32::EPSILON);
        calibration.measured_rate = Some((consumed as f32 / elapsed_hours).clamp(0.0, 100.0));
    }
    let remaining = calibration
        .measured_rate
        .is_none()
        .then(|| BATTERY_CALIBRATION_SECONDS.saturating_sub(elapsed_seconds));
    (calibration.measured_rate, remaining)
}

fn calibration_estimate(snapshot: &ProfilerSnapshot) -> f32 {
    let interval_cost = if cfg!(target_os = "android") {
        match snapshot.interval_seconds {
            0..=1 => 22.0,
            2..=30 => 20.0,
            31..=60 => 18.0,
            61..=300 => 10.0,
            301..=600 => 7.0,
            _ => 5.0,
        }
    } else {
        match snapshot.interval_seconds {
            0..=1 => 20.0,
            2..=30 => 18.0,
            31..=60 => 16.0,
            61..=300 => 8.0,
            301..=600 => 5.0,
            _ => 3.0,
        }
    };
    let provider_factor = match snapshot.location.provider {
        felrax_core::platform::gps::LocationProviderKind::AndroidGps => 1.0,
        felrax_core::platform::gps::LocationProviderKind::AndroidNetwork => 0.55,
        felrax_core::platform::gps::LocationProviderKind::WindowsLocation
        | felrax_core::platform::gps::LocationProviderKind::LinuxGpsd
        | felrax_core::platform::gps::LocationProviderKind::LinuxLocationApi
        | felrax_core::platform::gps::LocationProviderKind::NetworkLocation
        | felrax_core::platform::gps::LocationProviderKind::SerialGps => 0.55,
        felrax_core::platform::gps::LocationProviderKind::Nmea => 0.55,
        felrax_core::platform::gps::LocationProviderKind::Browser => 0.4,
        _ => 0.3,
    };
    let cpu = snapshot.resources.cpu_percent.unwrap_or_default() * 0.02;
    let network = (snapshot.network_rate_bytes as f32 / 100_000.0).min(2.0);
    (interval_cost * provider_factor + cpu + network).clamp(0.1, 100.0)
}
