use felrax_core::platform::location::{LocationProviderKind, LocationStatus};
use felrax_core::platform::{PowerActivityState, battery_percent};
use std::collections::VecDeque;
use web_time::{Duration, Instant};

#[cfg(any(target_os = "linux", target_os = "windows"))]
use felrax_core::platform::gpu_percent;
#[cfg(not(target_arch = "wasm32"))]
use sysinfo::{Pid, ProcessesToUpdate, System};

const SAMPLE_INTERVAL: Duration = Duration::from_secs(2);

#[derive(Clone, Copy, Default)]
pub(super) struct ResourceSample {
    pub(super) cpu_percent: Option<f32>,
    pub(super) gpu_percent: Option<f32>,
    pub(super) memory_bytes: Option<u64>,
    pub(super) battery_percent: Option<u8>,
}

#[cfg(not(target_arch = "wasm32"))]
pub(super) struct ResourceSampler {
    system: Option<System>,
    pid: Pid,
    #[cfg(target_os = "android")]
    process_cpu_sample: Option<(Instant, u64)>,
    last_sample: Instant,
    last_battery_sample: Instant,
    sample: ResourceSample,
}

#[cfg(target_arch = "wasm32")]
pub(super) struct ResourceSampler {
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
pub(super) struct BatteryCalibration {
    pub(super) history: VecDeque<(Instant, u8)>,
    pub(super) measured_rate: Option<f32>,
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
            system: System::new().ok(),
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
    pub(super) fn sample(&mut self) -> ResourceSample {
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
            if let Some(value) = battery_percent() {
                self.sample.battery_percent = Some(value);
            }
        }

        #[cfg(target_os = "android")]
        {
            self.sample.gpu_percent = None;
            self.sample.cpu_percent = process_cpu_percent(&mut self.process_cpu_sample);
            if let Some(system) = self.system.as_mut() {
                system.refresh_memory();
                system.refresh_processes(ProcessesToUpdate::Some(&[self.pid]), false);
                self.sample.memory_bytes = system.process(self.pid).map(|process| process.memory());
            }
        }

        #[cfg(all(not(target_os = "android"), not(target_arch = "wasm32")))]
        {
            self.sample.gpu_percent = gpu_percent();
            if let Some(system) = self.system.as_mut() {
                system.refresh_cpu_usage();
                system.refresh_memory();
                system.refresh_processes(ProcessesToUpdate::Some(&[self.pid]), false);
                let logical_cpus = system.cpus().len().max(1) as f32;
                self.sample.cpu_percent = system
                    .process(self.pid)
                    .map(|process| (process.cpu_usage() / logical_cpus).clamp(0.0, 100.0));
                self.sample.memory_bytes = system.process(self.pid).map(|process| process.memory());
            }
        }

        self.sample
    }
}

#[derive(Clone)]
pub(super) struct ProfilerSnapshot {
    pub(super) resources: ResourceSample,
    pub(super) measured_drain_per_hour: Option<f32>,
    pub(super) drain_floor_applied: bool,
    pub(super) active_drain_per_hour: Option<f32>,
    pub(super) background_drain_per_hour: Option<f32>,
    pub(super) battery_calibration_remaining_seconds: Option<u64>,
    pub(super) activity_state: PowerActivityState,
    pub(super) network_rate_bytes: u64,
    pub(super) location: LocationStatus,
    pub(super) runtime_work_ms: u64,
    pub(super) runtime_wait_ms: u64,
    pub(super) protocol_work_ms: u64,
    pub(super) protocol_queued: usize,
    pub(super) runtime_queued_events: usize,
    pub(super) persistence_pending: usize,
    pub(super) persistence_last_flush_ms: u64,
    pub(super) location_enabled: bool,
    pub(super) interval_seconds: u32,
    pub(super) protocol_activity_percent: f32,
    pub(super) transport_events: usize,
}

pub(super) fn update_battery_calibration(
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

pub(super) fn calibration_estimate(snapshot: &ProfilerSnapshot) -> f32 {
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
        LocationProviderKind::AndroidGps => 1.0,
        LocationProviderKind::AndroidNetwork => 0.55,
        LocationProviderKind::WindowsLocation
        | LocationProviderKind::LinuxGpsd
        | LocationProviderKind::LinuxLocationApi
        | LocationProviderKind::NetworkLocation
        | LocationProviderKind::SerialGps => 0.55,
        LocationProviderKind::Nmea => 0.55,
        LocationProviderKind::Browser => 0.4,
        _ => 0.3,
    };
    let cpu = snapshot.resources.cpu_percent.unwrap_or_default() * 0.02;
    let network = (snapshot.network_rate_bytes as f32 / 100_000.0).min(2.0);
    (interval_cost * provider_factor + cpu + network).clamp(0.1, 100.0)
}
