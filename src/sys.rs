//! System figures for the clock line and the System pane: CPU time, memory,
//! swap, load and uptime. Linux reads /proc; macOS asks the kernel through
//! Mach and sysctl. Anything a platform can't tell us comes back as None.

/// Load averages over 1, 5 and 15 minutes.
pub fn load() -> Option<[f64; 3]> {
    let mut v = [0f64; 3];
    // SAFETY: v holds exactly the three doubles asked for
    let n = unsafe { libc::getloadavg(v.as_mut_ptr(), 3) };
    (n == 3).then_some(v)
}

/// Seconds since boot.
pub fn uptime() -> Option<f64> {
    imp::uptime()
}

/// (idle, total) CPU time in ticks since boot, summed over every core.
pub fn cpu_times() -> Option<(u64, u64)> {
    imp::cpu_times()
}

/// (used, total) memory in KiB. Used is what apps hold, not the file cache.
pub fn memory() -> Option<(f64, f64)> {
    imp::memory()
}

/// (used, total) swap in KiB.
pub fn swap() -> Option<(f64, f64)> {
    imp::swap()
}

/// "3h 12m", "2d 4h", "40m".
pub fn uptime_text(secs: f64) -> String {
    let m = (secs / 60.0) as u64;
    match (m / 1440, m / 60 % 24, m % 60) {
        (0, 0, m) => format!("{m}m"),
        (0, h, m) => format!("{h}h {m}m"),
        (d, h, _) => format!("{d}d {h}h"),
    }
}

#[cfg(not(target_os = "macos"))]
mod imp {
    fn meminfo() -> Option<String> {
        std::fs::read_to_string("/proc/meminfo").ok()
    }

    fn field(m: &str, k: &str) -> Option<f64> {
        m.lines()
            .find(|l| l.starts_with(k))
            .and_then(|l| l.split_whitespace().nth(1))
            .and_then(|v| v.parse().ok())
    }

    pub fn uptime() -> Option<f64> {
        std::fs::read_to_string("/proc/uptime")
            .ok()?
            .split_whitespace()
            .next()?
            .parse()
            .ok()
    }

    pub fn cpu_times() -> Option<(u64, u64)> {
        let text = std::fs::read_to_string("/proc/stat").ok()?;
        let line = text.lines().next()?.strip_prefix("cpu ")?;
        let v: Vec<u64> = line
            .split_whitespace()
            .filter_map(|x| x.parse().ok())
            .collect();
        let idle = v.get(3)? + v.get(4).unwrap_or(&0); // idle + iowait
        Some((idle, v.iter().take(8).sum()))
    }

    pub fn memory() -> Option<(f64, f64)> {
        let m = meminfo()?;
        let total = field(&m, "MemTotal:")?;
        let avail = field(&m, "MemAvailable:")?;
        Some((total - avail, total))
    }

    pub fn swap() -> Option<(f64, f64)> {
        let m = meminfo()?;
        let total = field(&m, "SwapTotal:")?;
        let free = field(&m, "SwapFree:")?;
        Some((total - free, total))
    }
}

#[cfg(target_os = "macos")]
mod imp {
    use std::{ffi::CStr, mem};

    /// A fixed-size sysctl value, by name.
    fn sysctl<T: Copy>(name: &CStr) -> Option<T> {
        let mut out = mem::MaybeUninit::<T>::zeroed();
        let mut len = mem::size_of::<T>();
        // SAFETY: out has room for len bytes; the kernel writes at most len
        let rc = unsafe {
            libc::sysctlbyname(
                name.as_ptr(),
                out.as_mut_ptr().cast(),
                &mut len,
                std::ptr::null_mut(),
                0,
            )
        };
        // SAFETY: the call succeeded and filled the whole value
        (rc == 0 && len == mem::size_of::<T>()).then(|| unsafe { out.assume_init() })
    }

    /// The host port, asked for once: every call to mach_host_self takes
    /// another reference on it.
    fn host() -> libc::mach_port_t {
        static HOST: std::sync::OnceLock<libc::mach_port_t> = std::sync::OnceLock::new();
        // libc points at the mach2 crate, but the call is stable and this is
        // the only one we need
        #[allow(deprecated)]
        // SAFETY: mach_host_self has no preconditions
        *HOST.get_or_init(|| unsafe { libc::mach_host_self() })
    }

    pub fn uptime() -> Option<f64> {
        let boot: libc::timeval = sysctl(c"kern.boottime")?;
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .ok()?
            .as_secs_f64();
        let since = boot.tv_sec as f64 + boot.tv_usec as f64 / 1e6;
        (now > since).then_some(now - since)
    }

    pub fn cpu_times() -> Option<(u64, u64)> {
        let mut info: libc::host_cpu_load_info = unsafe { mem::zeroed() };
        let mut count = libc::HOST_CPU_LOAD_INFO_COUNT;
        // SAFETY: info is a host_cpu_load_info and count says how many
        // integers it holds
        let rc = unsafe {
            libc::host_statistics(
                host(),
                libc::HOST_CPU_LOAD_INFO,
                (&mut info as *mut libc::host_cpu_load_info).cast(),
                &mut count,
            )
        };
        if rc != libc::KERN_SUCCESS {
            return None;
        }
        let t = info.cpu_ticks.map(u64::from);
        Some((t[libc::CPU_STATE_IDLE as usize], t.iter().sum()))
    }

    pub fn memory() -> Option<(f64, f64)> {
        let total: u64 = sysctl(c"hw.memsize")?;
        let mut vm: libc::vm_statistics64 = unsafe { mem::zeroed() };
        let mut count = libc::HOST_VM_INFO64_COUNT;
        // SAFETY: vm is a vm_statistics64 and count says how many integers
        // it holds; an older kernel fills fewer and lowers count
        let rc = unsafe {
            libc::host_statistics64(
                host(),
                libc::HOST_VM_INFO64,
                (&mut vm as *mut libc::vm_statistics64).cast(),
                &mut count,
            )
        };
        if rc != libc::KERN_SUCCESS {
            return None;
        }
        // SAFETY: sysconf has no preconditions
        let page = unsafe { libc::sysconf(libc::_SC_PAGESIZE) }.max(4096) as f64;
        // what Activity Monitor calls memory used: app memory, wired and
        // compressed
        let app = vm.internal_page_count.saturating_sub(vm.purgeable_count) as f64;
        let used = (app + vm.wire_count as f64 + vm.compressor_page_count as f64) * page;
        let total = total as f64;
        Some((used.min(total) / 1024.0, total / 1024.0))
    }

    pub fn swap() -> Option<(f64, f64)> {
        let s: libc::xsw_usage = sysctl(c"vm.swapusage")?;
        Some((s.xsu_used as f64 / 1024.0, s.xsu_total as f64 / 1024.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn figures_on_this_machine() {
        let (used, total) = memory().expect("memory");
        assert!(total > 0.0 && used > 0.0 && used <= total);
        let (idle, all) = cpu_times().expect("cpu");
        assert!(all > 0 && idle <= all);
        assert!(uptime().expect("uptime") > 0.0);
        assert!(load().is_some());
        assert!(swap().is_some());
    }

    #[test]
    fn uptime_reads_well() {
        assert_eq!(uptime_text(40.0 * 60.0), "40m");
        assert_eq!(uptime_text(3.0 * 3600.0 + 12.0 * 60.0), "3h 12m");
        assert_eq!(uptime_text(2.0 * 86400.0 + 4.0 * 3600.0), "2d 4h");
    }
}
