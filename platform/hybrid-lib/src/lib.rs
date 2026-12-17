//! gpu-host's library with Smelt's offload executor (Cargo.toml): reims-vgpu-c's exported C API,
//! linked in whole, and an initializer that installs `smelt_platform::hybrid` as the library
//! loads (off unless `SMELT_HYBRID` is set).

pub use reims_vgpu_c;

extern "C" fn smelt_hybrid_init() {
    // A panic must not cross the loader.
    let _ = std::panic::catch_unwind(smelt_platform::hybrid::install);
}

#[used]
#[cfg_attr(any(target_os = "linux", target_os = "android"), unsafe(link_section = ".init_array"))]
#[cfg_attr(target_os = "macos", unsafe(link_section = "__DATA,__mod_init_func"))]
static INIT: extern "C" fn() = smelt_hybrid_init;
