//! GPU utilization via the Windows Performance Counter interface (PDH).
//!
//! `sysinfo` has no GPU percentage, so we read the `\GPU Engine\Utilization
//! Percentage` counter (English name, locale-independent) and sum the non-idle
//! engines per adapter. On a multi-GPU machine we report the busiest one,
//! which is the number you glance at anyway.

#![cfg(target_os = "windows")]

use windows::Win32::System::Performance::{
    PdhAddEnglishCounterW, PdhCloseQuery, PdhCollectQueryData, PdhGetFormattedCounterArrayW,
    PdhOpenQueryW, PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_DOUBLE, PDH_HCOUNTER, PDH_HQUERY,
};
use windows_core::{PCWSTR, PWSTR};

pub struct GpuMonitor {
    query: PDH_HQUERY,
    counter: PDH_HCOUNTER,
    /// adapter id -> summed utilization, busiest first
    pub adapters: Vec<(String, f32)>,
    pub available: bool,
}

impl GpuMonitor {
    pub fn new() -> Self {
        let mut monitor = Self {
            query: PDH_HQUERY::default(),
            counter: PDH_HCOUNTER::default(),
            adapters: Vec::new(),
            available: false,
        };
        unsafe { monitor.init() };
        monitor
    }

    unsafe fn init(&mut self) {
        unsafe {
            let mut query = PDH_HQUERY::default();
            if PdhOpenQueryW(PCWSTR::null(), 0, &raw mut query) != 0 {
                return;
            }
            self.query = query;

            for path in [
                r"\GPU Engine(*)\Utilization Percentage",
                r"\GPU Engine\Utilization Percentage",
            ] {
                let wide: Vec<u16> = path.encode_utf16().chain([0]).collect();
                let mut counter = PDH_HCOUNTER::default();
                if PdhAddEnglishCounterW(self.query, PCWSTR(wide.as_ptr()), 0, &raw mut counter) == 0 {
                    self.counter = counter;
                    self.available = true;
                    break;
                }
            }
            if self.available {
                let _ = PdhCollectQueryData(self.query);
            }
        }
    }

    /// Poll once. Returns the busiest adapter's utilization (0..=100).
    pub fn poll(&mut self) -> f32 {
        if !self.available {
            return 0.0;
        }
        unsafe {
            if PdhCollectQueryData(self.query) != 0 {
                return self.busiest();
            }
            let mut size: u32 = 0;
            let mut count: u32 = 0;
            let _ = PdhGetFormattedCounterArrayW(
                self.counter,
                PDH_FMT_DOUBLE,
                &raw mut size,
                &raw mut count,
                None,
            );
            if size == 0 || count == 0 {
                return self.busiest();
            }
            let mut buffer = vec![0_u8; size as usize];
            if PdhGetFormattedCounterArrayW(
                self.counter,
                PDH_FMT_DOUBLE,
                &raw mut size,
                &raw mut count,
                Some(buffer.as_mut_ptr() as *mut PDH_FMT_COUNTERVALUE_ITEM_W),
            ) != 0
            {
                return self.busiest();
            }
            let stride = std::mem::size_of::<PDH_FMT_COUNTERVALUE_ITEM_W>();
            let mut by_adapter: Vec<(String, f32)> = Vec::new();
            for i in 0..count as usize {
                let offset = i * stride;
                if offset + stride > buffer.len() {
                    break;
                }
                let item =
                    std::ptr::read(buffer.as_ptr().add(offset) as *const PDH_FMT_COUNTERVALUE_ITEM_W);
                let value = match item.FmtValue.Anonymous.doubleValue {
                    v if v.is_finite() && v > 0.0 => v as f32,
                    _ => 0.0,
                };
                let name = read_pwstr(item.szName);
                let adapter = adapter_of(&name);
                match by_adapter.iter_mut().find(|(a, _)| *a == adapter) {
                    Some((_, total)) => *total += value,
                    None => by_adapter.push((adapter, value)),
                }
            }
            by_adapter
                .sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
            if !by_adapter.is_empty() {
                self.adapters = by_adapter;
            }
            self.busiest()
        }
    }

    fn busiest(&self) -> f32 {
        self.adapters
            .first()
            .map(|(_, v)| v.clamp(0.0, 100.0))
            .unwrap_or(0.0)
    }
}

impl Drop for GpuMonitor {
    fn drop(&mut self) {
        if !self.query.is_invalid() {
            unsafe {
                let _ = PdhCloseQuery(self.query);
            }
        }
    }
}

fn read_pwstr(ptr: PWSTR) -> String {
    if ptr.is_null() {
        return String::new();
    }
    unsafe {
        let mut len = 0_usize;
        while *ptr.0.add(len) != 0 {
            len += 1;
        }
        let slice = std::slice::from_raw_parts(ptr.0, len);
        String::from_utf16_lossy(slice)
    }
}

/// Instance names look like `pid_1234_luid_0x00000000_0x0000ABCD_phys_0_eng_0_engtype_3D`.
/// The LUID pair distinguishes adapters; keep just that.
fn adapter_of(instance: &str) -> String {
    let parts: Vec<&str> = instance.split('_').collect();
    if let Some(pos) = parts.iter().position(|p| *p == "luid") {
        let tail: Vec<&str> = parts[pos + 1..].iter().take(2).copied().collect();
        if !tail.is_empty() {
            return tail.join("_");
        }
    }
    instance.to_string()
}
