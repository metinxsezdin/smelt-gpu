//! Puts a thread of ours where gpu-host puts its own frame threads (`gpu/host/gpu_perf.hpp`): on every CPU but the slowest
//! kind, at nice -8. gpu-host chooses its threads by name and does not know ours.

/// The CPUs of a `related_cpus` line: numbers and `a-b` ranges.
fn cpulist(text: &str) -> Vec<usize> {
    let mut v = Vec::new();
    for part in text.split([' ', ',', '\n']).filter(|p| !p.is_empty()) {
        let (a, b) = part.split_once('-').unwrap_or((part, part));
        if let (Ok(a), Ok(b)) = (a.parse::<usize>(), b.parse::<usize>())
            && b < 1024
        {
            v.extend(a..=b);
        }
    }
    v
}

/// Every CPU but those of the lowest top frequency; empty where all are of one kind.
fn fast(policies: &[(u64, Vec<usize>)]) -> Vec<usize> {
    let slowest = policies.iter().map(|p| p.0).min().unwrap_or(0);
    let mut v: Vec<usize> = policies.iter().filter(|p| p.0 > slowest).flat_map(|p| p.1.iter().copied()).collect();
    v.sort_unstable();
    v
}

/// Places the calling thread, once a thread; `name` is for the log. What the kernel refuses is logged and left as it was.
pub fn place_this_thread(name: &str) {
    thread_local!(static DONE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) });
    if !DONE.replace(true) {
        place(name);
    }
}

#[cfg(not(any(target_os = "android", target_os = "linux")))]
fn place(_: &str) {}

#[cfg(any(target_os = "android", target_os = "linux"))]
fn place(name: &str) {
    use std::ffi::c_int;
    unsafe extern "C" {
        fn sched_setaffinity(pid: c_int, size: usize, mask: *const u64) -> c_int;
        fn setpriority(which: c_int, who: u32, prio: c_int) -> c_int;
        fn sched_getcpu() -> c_int;
    }
    let mut policies = Vec::new();
    for e in std::fs::read_dir("/sys/devices/system/cpu/cpufreq").into_iter().flatten().flatten() {
        let read = |f: &str| std::fs::read_to_string(e.path().join(f)).unwrap_or_default();
        if let Ok(khz) = read("cpuinfo_max_freq").trim().parse::<u64>() {
            policies.push((khz, cpulist(&read("related_cpus"))));
        }
    }
    let cpus = fast(&policies);
    let mut mask = [0u64; 16];
    for c in &cpus {
        mask[c / 64] |= 1 << (c % 64);
    }
    // SAFETY: plain calls on this thread (0); `mask` is as long as said. bionic's setpriority takes thread 0 as the caller's.
    let (was, affinity, nice) = unsafe {
        let was = sched_getcpu();
        let affinity = if cpus.is_empty() { Ok(()) } else { errno(sched_setaffinity(0, size_of_val(&mask), mask.as_ptr())) };
        (was, affinity, errno(setpriority(0, 0, -8)))
    };
    eprintln!("smelt-hybrid: cpu: {name} was on cpu {was}, now {cpus:?} {affinity:?}, nice -8 {nice:?}");
}

#[cfg(any(target_os = "android", target_os = "linux"))]
fn errno(r: std::ffi::c_int) -> Result<(), String> {
    if r == 0 { Ok(()) } else { Err(std::io::Error::last_os_error().to_string()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_slowest_kind_is_left_out() {
        assert_eq!(cpulist("0-1,4 6\n"), [0, 1, 4, 6]);
        assert_eq!(fast(&[(3782, vec![7]), (2246, vec![0, 1]), (3050, vec![2, 3, 4, 5, 6])]), [2, 3, 4, 5, 6, 7]);
        assert!(fast(&[(2000, vec![0, 1])]).is_empty());
    }
}
