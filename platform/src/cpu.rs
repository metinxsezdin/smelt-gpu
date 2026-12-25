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

/// `SMELT_UI_CPU`, which can be turned about (`ways`): the calling thread as [`place_this_thread`] has it, or as it was before the first call that placed it.
pub fn place_as(name: &str, fast: bool) {
    thread_local!(static WAS: std::cell::Cell<(bool, Option<Free>)> = const { std::cell::Cell::new((false, None)) });
    let (now, was) = WAS.get();
    if now == fast { return }
    match (fast, was) {
        (true, None) => { WAS.set((true, Some(Free::now()))); place(name) }
        (true, was) => { WAS.set((true, was)); place(name) }
        (false, was) => { WAS.set((false, was)); if let Some(w) = was { w.again() } }
    }
}

/// Where a thread may run, and its nice value.
#[derive(Clone, Copy)]
struct Free { #[cfg_attr(not(any(target_os = "android", target_os = "linux")), allow(dead_code))] mask: [u64; 16], #[cfg_attr(not(any(target_os = "android", target_os = "linux")), allow(dead_code))] nice: i32 }

#[cfg(not(any(target_os = "android", target_os = "linux")))]
impl Free {
    fn now() -> Free { Free { mask: [0; 16], nice: 0 } }
    fn again(self) {}
}

#[cfg(any(target_os = "android", target_os = "linux"))]
impl Free {
    fn now() -> Free {
        use std::ffi::c_int;
        unsafe extern "C" {
            fn sched_getaffinity(pid: c_int, size: usize, mask: *mut u64) -> c_int;
            fn getpriority(which: c_int, who: u32) -> c_int;
        }
        let mut mask = [0u64; 16];
        // SAFETY: plain calls on this thread; `mask` is as long as said.
        let (r, nice) = unsafe { (sched_getaffinity(0, size_of_val(&mask), mask.as_mut_ptr()), getpriority(0, 0)) };
        Free { mask: if r < 0 { [0; 16] } else { mask }, nice }
    }

    fn again(self) {
        use std::ffi::c_int;
        unsafe extern "C" {
            fn sched_setaffinity(pid: c_int, size: usize, mask: *const u64) -> c_int;
            fn setpriority(which: c_int, who: u32, prio: c_int) -> c_int;
        }
        // SAFETY: as above. A mask that could not be read is not set.
        unsafe {
            if self.mask != [0; 16] { sched_setaffinity(0, size_of_val(&self.mask), self.mask.as_ptr()); }
            setpriority(0, 0, self.nice);
        }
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

/// `SMELT_UI_HINT=1` (`2`: `ways`): Android's own word for a thread whose work is short and late: a session of performance hints (`android/performance_hint.h`, API 33) with the calling thread alone in it,
/// which is told what each piece of its work took. It changes nothing but how fast the system lets this thread run.
pub mod hint {
    /// What a piece of work should take: far under what it does, so that the system always hears that it is late.
    pub const TARGET_NS: i64 = 1_000_000;

    /// This thread's piece of work took `us` microseconds. The first call makes the session; one that the phone refuses is said once, and then nothing more is done.
    pub fn took(us: u64) {
        thread_local!(static SESSION: std::cell::RefCell<Option<Option<Session>>> = const { std::cell::RefCell::new(None) });
        if !crate::ways::HINT.on() {
            // Turned about: none in this block, so what the last one brought ends with it. One that the phone refused is not asked for again.
            SESSION.with_borrow_mut(|s| if matches!(s, Some(Some(_))) { *s = None });
            return;
        }
        if us == 0 { return }
        SESSION.with_borrow_mut(|s| {
            let s = s.get_or_insert_with(|| match Session::new() {
                Ok(s) => {
                    static SAID: std::sync::Once = std::sync::Once::new();
                    SAID.call_once(|| eprintln!("smelt-hybrid: cpu: a session of performance hints for this thread alone, target {TARGET_NS} ns"));
                    Some(s)
                }
                Err(e) => { eprintln!("smelt-hybrid: cpu: no session of performance hints: {e}"); None }
            });
            if let Some(Err(e)) = s.as_ref().map(|s| s.took(us)) {
                eprintln!("smelt-hybrid: cpu: the session of performance hints ended: error {e}");
                *s = None;
            }
        });
    }

    #[cfg(target_os = "android")]
    struct Session { of: *mut std::ffi::c_void, report: unsafe extern "C" fn(*mut std::ffi::c_void, i64) -> i32, close: unsafe extern "C" fn(*mut std::ffi::c_void) }

    #[cfg(target_os = "android")]
    impl Drop for Session {
        // SAFETY: a live session of this thread's, closed once.
        fn drop(&mut self) { unsafe { (self.close)(self.of) } }
    }

    #[cfg(target_os = "android")]
    impl Session {
        fn new() -> Result<Session, String> {
            use std::ffi::{CStr, c_char, c_int, c_void};
            unsafe extern "C" {
                fn dlopen(name: *const c_char, flags: c_int) -> *mut c_void;
                fn dlsym(lib: *mut c_void, name: *const c_char) -> *mut c_void;
                fn gettid() -> c_int;
            }
            let find = |lib: *mut c_void, name: &CStr| {
                // SAFETY: a library that stays open, and a name that ends with zero.
                let f = unsafe { dlsym(lib, name.as_ptr()) };
                if f.is_null() { Err(format!("this Android has no {name:?}")) } else { Ok(f) }
            };
            // SAFETY: a name that ends with zero; RTLD_NOW is 2. The library is the process's own already.
            let lib = unsafe { dlopen(c"libandroid.so".as_ptr(), 2) };
            if lib.is_null() { return Err("no libandroid.so".into()) }
            let (manager, create, report) = (find(lib, c"APerformanceHint_getManager")?, find(lib, c"APerformanceHint_createSession")?, find(lib, c"APerformanceHint_reportActualWorkDuration")?);
            let close = find(lib, c"APerformanceHint_closeSession")?;
            // SAFETY: the four functions as the NDK's header has them; the thread's number is read during the call.
            unsafe {
                let manager: unsafe extern "C" fn() -> *mut c_void = std::mem::transmute(manager);
                let create: unsafe extern "C" fn(*mut c_void, *const i32, usize, i64) -> *mut c_void = std::mem::transmute(create);
                let m = manager();
                if m.is_null() { return Err("no manager".into()) }
                let of = create(m, &gettid(), 1, TARGET_NS);
                if of.is_null() { return Err("refused".into()) }
                Ok(Session { of, report: std::mem::transmute::<*mut c_void, unsafe extern "C" fn(*mut c_void, i64) -> i32>(report), close: std::mem::transmute::<*mut c_void, unsafe extern "C" fn(*mut c_void)>(close) })
            }
        }

        fn took(&self, us: u64) -> Result<(), i32> {
            // SAFETY: a live session, used by the thread that made it.
            match unsafe { (self.report)(self.of, us as i64 * 1000) } { 0 => Ok(()), e => Err(e) }
        }
    }

    #[cfg(not(target_os = "android"))]
    struct Session;
    #[cfg(not(target_os = "android"))]
    impl Session {
        fn new() -> Result<Session, String> { Err("only on Android".into()) }
        fn took(&self, _: u64) -> Result<(), i32> { Ok(()) }
    }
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
