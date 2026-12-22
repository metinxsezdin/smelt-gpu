//! gpu-host's library (libreims_vgpu) with Smelt's offload executor (Cargo.toml): reims-vgpu-c's
//! exported C API, linked in whole, and an initializer that installs `smelt_platform::hybrid` as the
//! library loads (off unless `SMELT_HYBRID` is set).
//!
//! gpu-host links this library (DT_NEEDED), so the initializer runs before gpu-host's `main` and
//! before its `--env NAME=VALUE` arguments are `setenv`: the hook would read no `SMELT_HYBRID` and
//! stay off (COUNT run 1, 2026-12-18). The loader passes `argc, argv, envp` to `.init_array`
//! functions (bionic and glibc), so the initializer applies gpu-host's `--env SMELT_*` pairs itself
//! first. Its line goes to stderr (gpu-host.log): `log`'s logger is not installed yet at load.

use std::ffi::{CStr, c_char, c_int};

pub use reims_vgpu_c;

/// `--env NAME=VALUE` pairs whose NAME starts with `SMELT_`, from gpu-host's arguments.
fn smelt_env(args: &[String]) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for w in args.windows(2) {
        if w[0] == "--env"
            && let Some((k, v)) = w[1].split_once('=')
            && k.starts_with("SMELT_")
        {
            out.push((k.to_string(), v.to_string()));
        }
    }
    out
}

unsafe fn args(argc: c_int, argv: *const *const c_char) -> Vec<String> {
    if argv.is_null() || argc <= 0 {
        return Vec::new();
    }
    (0..argc as usize)
        .filter_map(|i| {
            let p = unsafe { *argv.add(i) };
            (!p.is_null()).then(|| unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned())
        })
        .collect()
}

extern "C" fn smelt_hybrid_init(argc: c_int, argv: *const *const c_char, _envp: *const *const c_char) {
    // A panic must not cross the loader.
    let _ = std::panic::catch_unwind(|| {
        let set = smelt_env(&unsafe { args(argc, argv) });
        for (k, v) in &set {
            // Single-threaded: the loader runs initializers before main.
            unsafe { std::env::set_var(k, v) };
        }
        eprintln!(
            "smelt-hybrid: mode={} (lib loaded, {} SMELT_ value(s) from --env)",
            std::env::var("SMELT_HYBRID").unwrap_or_else(|_| "off".into()),
            set.len()
        );
        smelt_platform::hybrid::install();
    });
}

#[cfg(target_os = "android")]
mod reader;

#[used]
#[cfg_attr(any(target_os = "linux", target_os = "android"), unsafe(link_section = ".init_array"))]
#[cfg_attr(target_os = "macos", unsafe(link_section = "__DATA,__mod_init_func"))]
static INIT: extern "C" fn(c_int, *const *const c_char, *const *const c_char) = smelt_hybrid_init;

#[cfg(test)]
mod tests {
    #[test]
    fn picks_only_smelt_env_pairs() {
        let a: Vec<String> = ["gpu-host", "-v", "--env", "M2V_X=0", "--env", "SMELT_HYBRID=shadow", "--env", "SMELT_HYBRID_DUMP=a=b", "--env"]
            .iter().map(|s| s.to_string()).collect();
        assert_eq!(super::smelt_env(&a), vec![("SMELT_HYBRID".into(), "shadow".into()), ("SMELT_HYBRID_DUMP".into(), "a=b".into())]);
    }
}
