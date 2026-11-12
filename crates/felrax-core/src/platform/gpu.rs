//! GPU platform setup for platform services.

#[cfg(target_os = "linux")]
pub fn gpu_percent() -> Option<f32> {
    use std::fs;

    let mut usage = None;
    for entry in fs::read_dir("/sys/class/drm").ok()?.flatten() {
        let device = entry.path().join("device");
        if !device.is_dir() {
            continue;
        }
        let candidates = [
            device.join("gpu_busy_percent"),
            device.join("gt_busy_percent"),
            device.join("gt/gt0/gt_busy_percent"),
        ];
        for path in candidates {
            if let Some(value) = fs::read_to_string(path)
                .ok()
                .and_then(|value| value.trim().parse::<f32>().ok())
            {
                usage = Some(usage.map_or(value, |current: f32| current.max(value)));
            }
        }
    }
    usage.map(|value| value.clamp(0.0, 100.0))
}

#[cfg(target_os = "windows")]
pub fn gpu_percent() -> Option<f32> {
    use parking_lot::Mutex;
    use std::{ptr, sync::OnceLock};
    use windows_sys::Win32::System::Performance::{
        PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_DOUBLE, PDH_HCOUNTER, PDH_HQUERY,
        PDH_INSUFFICIENT_BUFFER, PDH_MORE_DATA, PdhAddEnglishCounterW, PdhCloseQuery,
        PdhCollectQueryData, PdhGetFormattedCounterArrayW, PdhOpenQueryW,
    };

    struct Sampler {
        query: usize,
        counter: usize,
        primed: bool,
    }

    impl Drop for Sampler {
        fn drop(&mut self) {
            if self.query != 0 {
                unsafe { PdhCloseQuery(self.query as PDH_HQUERY) };
            }
        }
    }

    static SAMPLER: OnceLock<Mutex<Option<Sampler>>> = OnceLock::new();
    let sampler = SAMPLER.get_or_init(|| Mutex::new(None));
    let mut sampler = sampler.lock();
    if sampler.is_none() {
        let mut query: PDH_HQUERY = ptr::null_mut();
        let path: Vec<u16> = "\\GPU Engine(*)\\Utilization Percentage\0"
            .encode_utf16()
            .collect();
        let mut counter: PDH_HCOUNTER = ptr::null_mut();
        let opened = unsafe { PdhOpenQueryW(ptr::null(), 0, &mut query) } == 0;
        let added =
            opened && unsafe { PdhAddEnglishCounterW(query, path.as_ptr(), 0, &mut counter) } == 0;
        if !added {
            if opened {
                unsafe { PdhCloseQuery(query) };
            }
            return None;
        }
        *sampler = Some(Sampler {
            query: query as usize,
            counter: counter as usize,
            primed: false,
        });
    }

    let state = sampler.as_mut()?;
    let query = state.query as PDH_HQUERY;
    let counter = state.counter as PDH_HCOUNTER;
    if unsafe { PdhCollectQueryData(query) } != 0 {
        return None;
    }
    if !state.primed {
        state.primed = true;
        return None;
    }

    let mut buffer_size = 0u32;
    let mut item_count = 0u32;
    let status = unsafe {
        PdhGetFormattedCounterArrayW(
            counter,
            PDH_FMT_DOUBLE,
            &mut buffer_size,
            &mut item_count,
            ptr::null_mut(),
        )
    };
    if status != PDH_INSUFFICIENT_BUFFER && status != PDH_MORE_DATA {
        return None;
    }
    if buffer_size == 0 || item_count == 0 {
        return None;
    }
    let item_size = std::mem::size_of::<PDH_FMT_COUNTERVALUE_ITEM_W>();
    let item_capacity = (buffer_size as usize).div_ceil(item_size);
    let mut buffer = vec![PDH_FMT_COUNTERVALUE_ITEM_W::default(); item_capacity];
    let status = unsafe {
        PdhGetFormattedCounterArrayW(
            counter,
            PDH_FMT_DOUBLE,
            &mut buffer_size,
            &mut item_count,
            buffer.as_mut_ptr(),
        )
    };
    if status != 0 {
        return None;
    }
    let items = buffer.as_ptr();
    let mut maximum = 0.0f32;
    for index in 0..item_count as usize {
        let value = unsafe { (*items.add(index)).FmtValue.Anonymous.doubleValue } as f32;
        if value.is_finite() {
            maximum = maximum.max(value);
        }
    }
    Some(maximum.clamp(0.0, 100.0))
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
pub fn gpu_percent() -> Option<f32> {
    None
}
