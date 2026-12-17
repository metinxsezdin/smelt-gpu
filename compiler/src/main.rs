//! `smelt-shaderc FILE ENTRY [NUM_REGS]`: print the IR before/after the passes, the register
//! allocation and the GPU operations the shader needs with their state.
use smelt_shaderc::{backend, lower, passes, regalloc};

fn main() {
    let a: Vec<String> = std::env::args().collect();
    if a.len() < 3 {
        eprintln!("usage: smelt-shaderc FILE(.metallib|.air|.bc) ENTRY [NUM_REGS]");
        std::process::exit(2);
    }
    let bytes = std::fs::read(&a[1]).unwrap_or_else(|e| panic!("{}: {e}", a[1]));
    let nregs = a.get(3).and_then(|s| s.parse().ok()).unwrap_or(32);
    let run = || -> Result<(), smelt_shaderc::Error> {
        let f = lower::lower_bytes(&bytes, &a[2])?;
        println!("== lowered\n{f}");
        let g = passes::optimise(&f)?;
        println!("== scalarised, folded, dead code removed\n{g}");
        let al = regalloc::allocate(
            &g,
            &regalloc::RegFile {
                num_regs: nregs,
                reserved: vec![],
            },
        )?;
        println!("== registers ({} at most live of {nregs})", al.max_live);
        for (i, r) in al.reg.iter().enumerate() {
            if let Some(r) = r {
                println!("  v{i} -> r{r}");
            }
        }
        println!("== GPU operations needed");
        for op in backend::needed_ops(&g) {
            let i = backend::info(op);
            println!(
                "  {:16} {:8} {}",
                format!("{op:?}"),
                format!("{:?}", i.state),
                i.note
            );
        }
        Ok(())
    };
    if let Err(e) = run() {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}
