//! For the `ui` feature: a name for the translator this build holds (`SMELT_TRANSLATOR`), which `src/uicache.rs` puts into its key. It is the
//! SHA-256 of everything that makes a pipeline's SPIR-V and Vulkan state: metal2vulkan, reims-vgpu's use of it, and the versions of what
//! they are built with; and of what reads a compile out of the driver's memory (`vcown`, `vendorgrab`) and keeps it. metal2vulkan's own `SEMANTICS_VERSION` is among it, but does not move with iDroid's patches.
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

fn files(at: &Path, out: &mut Vec<PathBuf>) {
    if at.is_file() {
        out.push(at.to_owned());
    } else if let Ok(dir) = std::fs::read_dir(at) {
        for e in dir.flatten() {
            let skip = ["target", "tests", "benches", "examples", ".git"].iter().any(|s| e.file_name() == *s);
            if !skip {
                files(&e.path(), out);
            }
        }
    }
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var_os("CARGO_FEATURE_UI").is_none() {
        return;
    }
    let here = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap());
    // Cargo.toml has the tree's place, in one line.
    let toml = std::fs::read_to_string(here.join("Cargo.toml")).unwrap();
    let reims = toml.lines().find(|l| l.starts_with("reims-vgpu-vulkan = ")).and_then(|l| l.split('"').nth(1)).map(PathBuf::from).expect("Cargo.toml names reims-vgpu-vulkan");
    let m2v = reims.join("../../../metal2vulkan/crates");
    let mut all = Vec::new();
    for at in [m2v.join("metal2vulkan"), m2v.join("metal2vulkan-air"), m2v.join("metal2vulkan-runtime"), reims.join("src/rt_platform"), reims.join("Cargo.toml"),
        here.join("hybrid-lib/Cargo.lock"), here.join("src/vcown.rs"), here.join("src/vendorgrab.rs"), here.join("src/uicache.rs")] {
        println!("cargo:rerun-if-changed={}", at.display());
        let n = all.len();
        files(&at, &mut all);
        assert!(all.len() > n, "nothing at {}", at.display());
    }
    all.sort();
    let mut h = Sha256::new();
    for f in &all {
        let b = std::fs::read(f).unwrap();
        // The name within its crate: the same tree elsewhere is the same translator.
        let name = f.strip_prefix(&m2v).or_else(|_| f.strip_prefix(&reims)).or_else(|_| f.strip_prefix(&here)).unwrap_or(f);
        h.update(name.to_string_lossy().as_bytes());
        h.update([0]);
        h.update((b.len() as u64).to_le_bytes());
        h.update(&b);
    }
    let hex: String = h.finalize().iter().map(|b| format!("{b:02x}")).collect();
    println!("cargo:rustc-env=SMELT_TRANSLATOR={hex}");
}
