//! Lightweight local host CPU and memory usage sampler for the Projects status bar.

use gpui::Task;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct SystemMetricsSnapshot {
    pub cpu_percent: f32,
    pub memory_used_bytes: u64,
    pub memory_total_bytes: u64,
    pub memory_percent: f32,
}

impl SystemMetricsSnapshot {
    pub(crate) fn rounded_cpu(&self) -> u8 {
        self.cpu_percent.round().clamp(0.0, 100.0) as u8
    }

    pub(crate) fn rounded_memory(&self) -> u8 {
        self.memory_percent.round().clamp(0.0, 100.0) as u8
    }

    pub(crate) fn display_changed(&self, other: &Self) -> bool {
        self.rounded_cpu() != other.rounded_cpu()
            || self.rounded_memory() != other.rounded_memory()
            || (self.memory_used_bytes / (100 * 1024 * 1024))
                != (other.memory_used_bytes / (100 * 1024 * 1024))
    }

    pub(crate) fn format_tooltip(&self) -> String {
        format!(
            "本机资源占用 · CPU {:.1}% · 内存 {} / {} ({}%)",
            self.cpu_percent.clamp(0.0, 100.0),
            format_gib(self.memory_used_bytes),
            format_gib(self.memory_total_bytes),
            self.rounded_memory(),
        )
    }
}

#[derive(Default)]
pub(crate) struct State {
    pub(crate) snapshot: Option<SystemMetricsSnapshot>,
    pub(crate) task: Option<Task<()>>,
}

impl State {
    pub(crate) fn snapshot(&self) -> Option<SystemMetricsSnapshot> {
        self.snapshot
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CpuTicks {
    idle: u64,
    total: u64,
}

pub(crate) fn cpu_percent_from_ticks(prev: CpuTicks, curr: CpuTicks) -> f32 {
    let delta_total = curr.total.saturating_sub(prev.total);
    if delta_total == 0 {
        return 0.0;
    }
    let delta_idle = curr.idle.saturating_sub(prev.idle).min(delta_total);
    let busy = delta_total.saturating_sub(delta_idle);
    ((busy as f64 / delta_total as f64) * 100.0).clamp(0.0, 100.0) as f32
}

pub(crate) fn format_gib(bytes: u64) -> String {
    const GIB: f64 = 1024.0 * 1024.0 * 1024.0;
    format!("{:.1} GB", bytes as f64 / GIB)
}

pub(crate) fn read_cpu_ticks() -> Option<CpuTicks> {
    platform::read_cpu_ticks()
}

pub(crate) fn read_memory_usage() -> Option<(u64, u64, f32)> {
    platform::read_memory_usage()
}

pub(crate) fn sample_snapshot(
    prev_ticks: Option<CpuTicks>,
) -> (Option<CpuTicks>, Option<SystemMetricsSnapshot>) {
    let curr_ticks = read_cpu_ticks();
    let Some((used, total, mem_percent)) = read_memory_usage() else {
        return (curr_ticks.or(prev_ticks), None);
    };
    let cpu_percent = match (prev_ticks, curr_ticks) {
        (Some(prev), Some(curr)) => cpu_percent_from_ticks(prev, curr),
        _ => 0.0,
    };
    (
        curr_ticks.or(prev_ticks),
        Some(SystemMetricsSnapshot {
            cpu_percent,
            memory_used_bytes: used,
            memory_total_bytes: total,
            memory_percent: mem_percent,
        }),
    )
}

#[cfg(target_os = "windows")]
mod platform {
    use super::CpuTicks;

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct FileTime {
        low_date_time: u32,
        high_date_time: u32,
    }

    impl FileTime {
        fn as_u64(self) -> u64 {
            ((self.high_date_time as u64) << 32) | (self.low_date_time as u64)
        }
    }

    #[repr(C)]
    struct MemoryStatusEx {
        dw_length: u32,
        dw_memory_load: u32,
        ull_total_phys: u64,
        ull_avail_phys: u64,
        ull_total_page_file: u64,
        ull_avail_page_file: u64,
        ull_total_virtual: u64,
        ull_avail_virtual: u64,
        ull_avail_extended_virtual: u64,
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetSystemTimes(
            idle_time: *mut FileTime,
            kernel_time: *mut FileTime,
            user_time: *mut FileTime,
        ) -> i32;
        fn GlobalMemoryStatusEx(buffer: *mut MemoryStatusEx) -> i32;
    }

    pub(super) fn read_cpu_ticks() -> Option<CpuTicks> {
        let mut idle = FileTime::default();
        let mut kernel = FileTime::default();
        let mut user = FileTime::default();
        let ok = unsafe { GetSystemTimes(&mut idle, &mut kernel, &mut user) };
        if ok == 0 {
            return None;
        }
        // On Windows, kernel time includes idle time.
        let idle = idle.as_u64();
        let total = kernel.as_u64().saturating_add(user.as_u64());
        Some(CpuTicks { idle, total })
    }

    pub(super) fn read_memory_usage() -> Option<(u64, u64, f32)> {
        let mut status = MemoryStatusEx {
            dw_length: std::mem::size_of::<MemoryStatusEx>() as u32,
            dw_memory_load: 0,
            ull_total_phys: 0,
            ull_avail_phys: 0,
            ull_total_page_file: 0,
            ull_avail_page_file: 0,
            ull_total_virtual: 0,
            ull_avail_virtual: 0,
            ull_avail_extended_virtual: 0,
        };
        let ok = unsafe { GlobalMemoryStatusEx(&mut status) };
        if ok == 0 || status.ull_total_phys == 0 {
            return None;
        }
        let total = status.ull_total_phys;
        let used = total.saturating_sub(status.ull_avail_phys);
        let percent = ((used as f64 / total as f64) * 100.0).clamp(0.0, 100.0) as f32;
        Some((used, total, percent))
    }
}

#[cfg(target_os = "linux")]
mod platform {
    use super::CpuTicks;

    pub(super) fn read_cpu_ticks() -> Option<CpuTicks> {
        let content = std::fs::read_to_string("/proc/stat").ok()?;
        let line = content.lines().next()?;
        let mut parts = line.split_whitespace();
        if parts.next()? != "cpu" {
            return None;
        }
        let values: Vec<u64> = parts.filter_map(|p| p.parse::<u64>().ok()).collect();
        if values.len() < 4 {
            return None;
        }
        let idle = values[3].saturating_add(values.get(4).copied().unwrap_or(0));
        let total = values.iter().copied().fold(0u64, u64::saturating_add);
        Some(CpuTicks { idle, total })
    }

    pub(super) fn read_memory_usage() -> Option<(u64, u64, f32)> {
        let content = std::fs::read_to_string("/proc/meminfo").ok()?;
        let mut total_kb = None;
        let mut avail_kb = None;
        for line in content.lines() {
            if let Some(rest) = line.strip_prefix("MemTotal:") {
                total_kb = rest.split_whitespace().next()?.parse::<u64>().ok();
            } else if let Some(rest) = line.strip_prefix("MemAvailable:") {
                avail_kb = rest.split_whitespace().next()?.parse::<u64>().ok();
            }
            if total_kb.is_some() && avail_kb.is_some() {
                break;
            }
        }
        let total = total_kb?.saturating_mul(1024);
        if total == 0 {
            return None;
        }
        let avail = avail_kb?.saturating_mul(1024);
        let used = total.saturating_sub(avail);
        let percent = ((used as f64 / total as f64) * 100.0).clamp(0.0, 100.0) as f32;
        Some((used, total, percent))
    }
}

#[cfg(target_os = "macos")]
mod platform {
    use super::CpuTicks;

    const HOST_CPU_LOAD_INFO: libc::integer_t = 3;
    const HOST_VM_INFO64: libc::integer_t = 4;
    const HOST_CPU_LOAD_INFO_COUNT: libc::mach_msg_type_number_t = 4;
    const HOST_VM_INFO64_COUNT: libc::mach_msg_type_number_t = 38;

    #[repr(C)]
    #[derive(Default)]
    struct HostCpuLoadInfo {
        cpu_ticks: [u32; 4],
    }

    #[repr(C)]
    #[derive(Default)]
    struct VmStatistics64 {
        free_count: u32,
        active_count: u32,
        inactive_count: u32,
        wire_count: u32,
        zero_fill_count: u64,
        reactivations: u64,
        pageins: u64,
        pageouts: u64,
        faults: u64,
        cow_faults: u64,
        lookups: u64,
        hits: u64,
        purges: u64,
        purgeable_count: u32,
        speculative_count: u32,
        decompressions: u64,
        compressions: u64,
        swapins: u64,
        swapouts: u64,
        compressor_page_count: u32,
        throttled_count: u32,
        external_page_count: u32,
        internal_page_count: u32,
        total_uncompressed_pages_in_compressor: u64,
    }

    unsafe extern "C" {
        fn mach_host_self() -> libc::mach_port_t;
        fn host_statistics(
            host_priv: libc::mach_port_t,
            flavor: libc::integer_t,
            host_info_out: *mut libc::integer_t,
            host_info_out_cnt: *mut libc::mach_msg_type_number_t,
        ) -> libc::kern_return_t;
        fn host_statistics64(
            host_priv: libc::mach_port_t,
            flavor: libc::integer_t,
            host_info_out: *mut libc::integer_t,
            host_info_out_cnt: *mut libc::mach_msg_type_number_t,
        ) -> libc::kern_return_t;
    }

    pub(super) fn read_cpu_ticks() -> Option<CpuTicks> {
        let mut info = HostCpuLoadInfo::default();
        let mut count = HOST_CPU_LOAD_INFO_COUNT;
        let kr = unsafe {
            host_statistics(
                mach_host_self(),
                HOST_CPU_LOAD_INFO,
                (&mut info as *mut HostCpuLoadInfo).cast(),
                &mut count,
            )
        };
        if kr != libc::KERN_SUCCESS {
            return None;
        }
        let idle = info.cpu_ticks[2] as u64;
        let total = info
            .cpu_ticks
            .iter()
            .map(|&v| v as u64)
            .fold(0u64, u64::saturating_add);
        Some(CpuTicks { idle, total })
    }

    pub(super) fn read_memory_usage() -> Option<(u64, u64, f32)> {
        let mut total: u64 = 0;
        let mut size = std::mem::size_of::<u64>();
        let mut mib = [libc::CTL_HW, libc::HW_MEMSIZE];
        let rc = unsafe {
            libc::sysctl(
                mib.as_mut_ptr(),
                2,
                (&mut total as *mut u64).cast(),
                &mut size,
                std::ptr::null_mut(),
                0,
            )
        };
        if rc != 0 || total == 0 {
            return None;
        }
        let mut vm = VmStatistics64::default();
        let mut count = HOST_VM_INFO64_COUNT;
        let kr = unsafe {
            host_statistics64(
                mach_host_self(),
                HOST_VM_INFO64,
                (&mut vm as *mut VmStatistics64).cast(),
                &mut count,
            )
        };
        if kr != libc::KERN_SUCCESS {
            return None;
        }
        let page_size = unsafe { libc::sysconf(libc::_SC_PAGESIZE) } as u64;
        let used_pages = (vm.active_count as u64)
            .saturating_add(vm.wire_count as u64)
            .saturating_add(vm.compressor_page_count as u64);
        let used = used_pages.saturating_mul(page_size).min(total);
        let percent = ((used as f64 / total as f64) * 100.0).clamp(0.0, 100.0) as f32;
        Some((used, total, percent))
    }
}

#[cfg(not(any(target_os = "windows", target_os = "linux", target_os = "macos")))]
mod platform {
    use super::CpuTicks;

    pub(super) fn read_cpu_ticks() -> Option<CpuTicks> {
        None
    }

    pub(super) fn read_memory_usage() -> Option<(u64, u64, f32)> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cpu_percent_computes_delta_ratio() {
        let prev = CpuTicks {
            idle: 1000,
            total: 2000,
        };
        let curr = CpuTicks {
            idle: 1300,
            total: 3000,
        };
        assert!((cpu_percent_from_ticks(prev, curr) - 70.0).abs() < 0.01);
        assert_eq!(cpu_percent_from_ticks(curr, curr), 0.0);
    }

    #[test]
    fn tooltip_formats_cpu_and_memory_in_gib() {
        let snap = SystemMetricsSnapshot {
            cpu_percent: 23.45,
            memory_used_bytes: 16 * 1024 * 1024 * 1024,
            memory_total_bytes: 32 * 1024 * 1024 * 1024,
            memory_percent: 50.0,
        };
        assert_eq!(snap.rounded_cpu(), 23);
        assert_eq!(snap.rounded_memory(), 50);
        assert_eq!(
            snap.format_tooltip(),
            "本机资源占用 · CPU 23.5% · 内存 16.0 GB / 32.0 GB (50%)"
        );
    }

    #[test]
    fn host_sampler_reads_live_memory_and_cpu() {
        let (ticks, snap) = sample_snapshot(None);
        assert!(ticks.is_some(), "expected host CPU ticks");
        let snap = snap.expect("expected host memory snapshot");
        assert!(snap.memory_total_bytes > 0);
        assert!(snap.memory_used_bytes <= snap.memory_total_bytes);
        assert!((0.0..=100.0).contains(&snap.memory_percent));
    }
}
