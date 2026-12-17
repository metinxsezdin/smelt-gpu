//! Shaders through the whole first half: AIR -> IR -> scalarise/fold/dce -> registers, run by the
//! IR interpreter (in SSA form and with the allocation applied) against results computed here
//! directly in Rust, independently of the IR.
//!
//! Inputs: metal2vulkan's own fixture text (`.ll`, read in place, never copied), our own `.ll`
//! in tests/shaders/, and two Apple-compiled `.air` files from the same fixtures. The `.ll` text is
//! assembled at test time by the system `clang -x ir` into the target directory.

use smelt_shaderc::interp::{run, Env};
use smelt_shaderc::ir::{BinOp, Func, Input, Op, Output, Scalar, Stage, Ty};
use smelt_shaderc::regalloc::{allocate, RegFile};
use smelt_shaderc::{backend, lower, passes, Error};
use std::path::{Path, PathBuf};
use std::process::Command;

/// metal2vulkan's fixture directory, relative to this crate (the second path into that tree,
/// beside the dependency path in Cargo.toml; see README).
const M2V_FIXTURES: &str = "../../idroid-build/iDroid/work/src/metal2vulkan/crates/metal2vulkan-validation/fixtures/public";

fn fixture(rel: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join(M2V_FIXTURES)
        .join(rel)
}
fn ours(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/shaders")
        .join(name)
}

/// Bitcode of an LLVM text file, made by the system clang.
fn assemble(ll: &Path) -> Vec<u8> {
    let out = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(ll.file_name().unwrap())
        .with_extension("bc");
    let st = Command::new("clang")
        .args(["-c", "-emit-llvm", "-x", "ir", "-Wno-override-module"])
        .arg(ll)
        .arg("-o")
        .arg(&out)
        .status()
        .expect("clang (Xcode command line tools) is needed to assemble .ll test inputs");
    assert!(st.success(), "clang failed on {}", ll.display());
    std::fs::read(out).unwrap()
}

fn compile_ll(ll: &Path, entry: &str) -> (Func, Func) {
    let f = lower::lower_bytes(&assemble(ll), entry).unwrap_or_else(|e| panic!("{entry}: {e}"));
    let g = passes::optimise(&f).unwrap();
    (f, g)
}

fn fb(x: f32) -> u32 {
    x.to_bits()
}

/// Run `g` in SSA form, the unoptimised scalar form of `f`, and `g` register-allocated in a small
/// file with reserved registers; all three must agree. Returns the SSA result.
fn run_all(f: &Func, g: &Func, env: &Env) -> smelt_shaderc::interp::Result_ {
    let plain = run(&passes::scalarise(f).unwrap(), env, None).unwrap();
    let opt = run(g, env, None).unwrap();
    assert_eq!(
        plain, opt,
        "folding/dead code changed the result of {}",
        g.name
    );
    let rf = RegFile {
        num_regs: 24,
        reserved: vec![0, 5],
    };
    let al = allocate(g, &rf).unwrap();
    assert!(al.reg.iter().flatten().all(|r| !rf.reserved.contains(r)));
    assert_eq!(
        run(g, env, Some(&al)).unwrap(),
        opt,
        "allocation changed the result of {}",
        g.name
    );
    opt
}

fn out(r: &smelt_shaderc::interp::Result_, o: Output, n: u8) -> Vec<u32> {
    (0..n).map(|k| r.outputs[&(o.clone(), k)]).collect()
}

const SAMPLES: [[f32; 4]; 3] = [
    [0.25, -0.5, 3.0, 1.0],
    [-1.0, 1.0, 0.1, 7.5],
    [1e10, -0.0, 0.3333, 2.0],
];

#[test]
fn vertex_varying_triangle() {
    let (f, g) = compile_ll(
        &fixture("vertex_varying_triangle.ll"),
        "vertex_varying_triangle",
    );
    assert_eq!(g.stage, Stage::Vertex);
    for s in SAMPLES {
        let mut env = Env::default();
        env.set(Input::VertexAttr { location: 0 }, &[fb(s[0]), fb(s[1])]);
        env.set(Input::VertexAttr { location: 1 }, &[fb(s[2]), fb(s[3])]);
        let r = run_all(&f, &g, &env);
        assert_eq!(
            out(&r, Output::Position, 4),
            [fb(s[0]), fb(s[1]), fb(0.0), fb(1.0)]
        );
        assert_eq!(
            out(
                &r,
                Output::Varying {
                    key: "generated(2uvDv2_f)".into()
                },
                2
            ),
            [fb(s[2]), fb(s[3])]
        );
    }
}

#[test]
fn fragment_varying_color() {
    let (f, g) = compile_ll(
        &fixture("fragment_varying_color.ll"),
        "fragment_varying_color",
    );
    for s in SAMPLES {
        let mut env = Env::default();
        env.set(
            Input::Varying {
                key: "generated(2uvDv2_f)".into(),
                flat: false,
                persp: true,
            },
            &[fb(s[0]), fb(s[1])],
        );
        let r = run_all(&f, &g, &env);
        assert_eq!(
            out(&r, Output::Color { target: 0 }, 4),
            [fb(s[0]), fb(s[1]), fb(0.5), fb(1.0)]
        );
    }
}

#[test]
fn fragment_constant_color() {
    let (f, g) = compile_ll(
        &fixture("fragment_constant_color.ll"),
        "fragment_constant_color",
    );
    let r = run_all(&f, &g, &Env::default());
    assert_eq!(
        out(&r, Output::Color { target: 0 }, 4),
        [fb(0.25), fb(0.5), fb(0.75), fb(1.0)]
    );
}

#[test]
fn fragment_center_flat() {
    let (f, g) = compile_ll(&fixture("fragment_center_flat.ll"), "center_flat");
    for (id, w) in [
        (0u32, 1.5f32),
        (7, -2.0),
        (0xffff_ffff, 0.0),
        (16_777_217, 3.0),
    ] {
        let mut env = Env::default();
        env.set(
            Input::Varying {
                key: "user(id)".into(),
                flat: true,
                persp: true,
            },
            &[id],
        );
        env.set(
            Input::Varying {
                key: "user(w)".into(),
                flat: true,
                persp: true,
            },
            &[fb(w)],
        );
        let r = run_all(&f, &g, &env);
        assert_eq!(
            out(&r, Output::Color { target: 0 }, 4),
            [fb(id as f32), fb(w), 0, 0]
        );
    }
}

#[test]
fn kernel_invert_word() {
    let (f, g) = compile_ll(&fixture("kernel_invert_word.ll"), "invert_word");
    for x in [0u32, 1, 0xdead_beef] {
        let mut env = Env::default();
        env.buffers.insert(0, vec![x]);
        assert_eq!(run_all(&f, &g, &env).buffers[&0], [!x]);
    }
}

/// Apple-compiled AIR (wrapped bitcode, not assembled here): out[vertex_id] = attribute 0.
#[test]
fn apple_air_ob3_vertex_input() {
    let bytes = std::fs::read(fixture("engine/ob3_vertex_input.air")).unwrap();
    let fl = lower::lower_bytes(&bytes, "ob3_vertex_input").unwrap();
    let g = passes::optimise(&fl).unwrap();
    for vid in [0u32, 3] {
        let mut env = Env::default();
        env.set(Input::VertexAttr { location: 0 }, &[0x1234_5678]);
        env.set(Input::Builtin("vertex_id".into()), &[vid]);
        env.buffers.insert(1, vec![0; 4]);
        let r = run_all(&fl, &g, &env);
        let mut want = vec![0; 4];
        want[vid as usize] = 0x1234_5678;
        assert_eq!(r.buffers[&1], want);
    }
}

#[test]
fn apple_air_ob3_stage_input_goes_through() {
    let bytes = std::fs::read(fixture("engine/ob3_stage_input.air")).unwrap();
    let g = smelt_shaderc::compile(&bytes, "ob3_stage_input").unwrap();
    assert!(g.is_scalar());
}

#[test]
fn vertex_uniform_transform() {
    let (f, g) = compile_ll(
        &ours("vertex_uniform_transform.ll"),
        "vertex_uniform_transform",
    );
    let (scale, off, tint) = (
        [2.0f32, 0.5, -1.0, 1.0],
        [0.1f32, 0.2, 0.3, 0.0],
        [0.25f32, 0.5, 0.75, 1.0],
    );
    let ubo: Vec<u32> = scale
        .iter()
        .chain(&off)
        .chain(&tint)
        .map(|x| fb(*x))
        .collect();
    for s in SAMPLES {
        let mut env = Env::default();
        env.set(Input::VertexAttr { location: 0 }, &s.map(fb));
        env.buffers.insert(1, ubo.clone());
        let r = run_all(&f, &g, &env);
        let want: Vec<u32> = (0..4).map(|k| fb(s[k] * scale[k] + off[k])).collect();
        assert_eq!(out(&r, Output::Position, 4), want);
        let want: Vec<u32> = (0..4).map(|k| fb(1.0 - tint[k])).collect();
        assert_eq!(
            out(
                &r,
                Output::Varying {
                    key: "user(color)".into()
                },
                4
            ),
            want
        );
    }
}

#[test]
fn fragment_uniform_tint_and_folding() {
    let (f, g) = compile_ll(&ours("fragment_uniform_tint.ll"), "fragment_uniform_tint");
    let tint = [0.5f32, 2.0, 0.1, 1.0];
    for s in SAMPLES {
        let mut env = Env::default();
        env.set(
            Input::Varying {
                key: "user(color)".into(),
                flat: false,
                persp: true,
            },
            &s.map(fb),
        );
        env.buffers.insert(0, tint.map(fb).to_vec());
        let r = run_all(&f, &g, &env);
        let c: Vec<f32> = (0..4).map(|k| s[k] * tint[k]).collect();
        let want = [
            fb(c[0] * 0.5),
            fb(c[1] + 1.0f32 / 3.0),
            fb(c[2]),
            fb(c[3] + f32::from_bits(1)),
        ];
        assert_eq!(out(&r, Output::Color { target: 0 }, 4), want);
    }
    // 2.0 * 0.25 folded; 1.0 / 3.0 (fdiv) and 2^-149 * 1.0 (subnormal) kept.
    let ops: Vec<&Op> = g.insts.iter().map(|i| &i.op).collect();
    assert!(ops.contains(&&Op::Const(vec![Some(fb(0.5))])));
    assert_eq!(
        ops.iter()
            .filter(|o| matches!(o, Op::Bin(BinOp::FDiv, ..)))
            .count(),
        1
    );
    assert_eq!(
        ops.iter()
            .filter(|o| matches!(o, Op::Bin(BinOp::FMul, ..)))
            .count(),
        6
    );
}

#[test]
fn kernel_int_ops() {
    let (f, g) = compile_ll(&ours("kernel_int_ops.ll"), "kernel_int_ops");
    for (a, b, tid) in [
        (5u32, 3u32, 0u32),
        (0xffff_fff0, 37, 1),
        (1000, 2000, 2),
        (u32::MAX, 0, 1),
    ] {
        let mut env = Env::default();
        env.set(Input::Builtin("thread_position_in_grid".into()), &[tid]);
        env.buffers.insert(0, vec![a, b]);
        env.buffers.insert(1, vec![0; 24]);
        let r = run_all(&f, &g, &env);
        let d = a.wrapping_sub(b);
        let want = [
            a << (b & 31),
            a & b,
            a.wrapping_mul(b),
            d,
            a.min(b),
            ((a as f32) * 0.5) as u32,
            d.wrapping_add(42),
            ((d as i32) >> 3) as u32,
        ];
        let base = 8 * tid as usize;
        assert_eq!(&r.buffers[&1][base..base + 8], &want);
        assert!(r.buffers[&1]
            .iter()
            .enumerate()
            .all(|(i, x)| (base..base + 8).contains(&i) || *x == 0));
    }
}

fn unsupported(rel: &str, entry: &str) -> String {
    match lower::lower_bytes(&assemble(&fixture(rel)), entry) {
        Err(Error::Unsupported(s)) => s,
        other => panic!("{entry}: expected Unsupported, got {other:?}"),
    }
}

#[test]
fn branches_textures_and_16_bit_are_refused() {
    let s = unsupported(
        "fragment_interpolate_in_branch_and_loop.ll",
        "interpolate_in_branch_and_loop",
    );
    eprintln!("interpolate_in_branch_and_loop: {s}");
    assert!(!s.is_empty());
    let s = unsupported(
        "kernel_texture_reads_and_queries.ll",
        "kernel_texture_reads_and_queries",
    );
    assert!(!s.is_empty());
    // half is lowered as f32 now; this kernel is refused at its half buffer access or its f16 math call
    let h = unsupported("kernel_half4_exp_and_logs.ll", "kernel_half4_exp_and_logs");
    assert!(h.contains("half") || h.contains("f16"), "{h}");
    eprintln!("kernel_half4_exp_and_logs: {h}");
}

/// The first vertex+fragment pair and what it needs from the GPU.
#[test]
fn first_pair_needed_ops() {
    use backend::GpuOp::*;
    let (_, v) = compile_ll(
        &fixture("vertex_varying_triangle.ll"),
        "vertex_varying_triangle",
    );
    let (_, fr) = compile_ll(
        &fixture("fragment_varying_color.ll"),
        "fragment_varying_color",
    );
    assert_eq!(
        backend::needed_ops(&v),
        [VertexAttrRead, ConstFloat, PositionWrite, VaryingWrite, End]
    );
    assert_eq!(
        backend::needed_ops(&fr),
        [VaryingRead, ConstFloat, ColorToUnorm8, PixelWrite, End]
    );
}

// ---- register allocator ----

/// n inputs, all live until the end: each output k = in[k] + in[n-1-k].
fn pressure(n: u32) -> Func {
    let mut f = Func {
        name: "pressure".into(),
        stage: Stage::Kernel,
        insts: vec![],
    };
    let i = Ty::scalar(Scalar::I32);
    let ins: Vec<u32> = (0..n)
        .map(|k| {
            f.push(
                i,
                Op::Input {
                    input: Input::VertexAttr { location: k },
                    comp: 0,
                },
            )
        })
        .collect();
    for k in 0..n {
        let s = f.push(
            i,
            Op::Bin(BinOp::Add, ins[k as usize], ins[(n - 1 - k) as usize]),
        );
        let m = f.push(i, Op::Bin(BinOp::Mul, s, ins[k as usize]));
        f.push(
            Ty::NONE,
            Op::Output {
                output: Output::Varying {
                    key: format!("o{k}"),
                },
                comp: 0,
                val: m,
            },
        );
    }
    f
}

#[test]
fn regalloc_pressure() {
    let n = 12;
    let g = pressure(n);
    let mut env = Env::default();
    for k in 0..n {
        env.set(Input::VertexAttr { location: k }, &[k * 7 + 1]);
    }
    let ssa = run(&g, &env, None).unwrap();
    for k in 0..n {
        let (a, b) = (k * 7 + 1, (n - 1 - k) * 7 + 1);
        assert_eq!(
            ssa.outputs[&(
                Output::Varying {
                    key: format!("o{k}")
                },
                0
            )],
            (a + b) * a
        );
    }
    // 12 inputs live at once, plus s and m = s * in[k] (a result never shares with its sources).
    let need = allocate(
        &g,
        &RegFile {
            num_regs: 64,
            reserved: vec![],
        },
    )
    .unwrap()
    .max_live;
    assert_eq!(need, n + 2);
    assert!(matches!(
        allocate(
            &g,
            &RegFile {
                num_regs: need,
                reserved: vec![3]
            }
        ),
        Err(Error::OutOfRegisters(_))
    ));
    let rf = RegFile {
        num_regs: need + 1,
        reserved: vec![3],
    };
    let al = allocate(&g, &rf).unwrap();
    assert!(al.reg.iter().flatten().all(|&r| r != 3 && r < need + 1));
    assert_eq!(run(&g, &env, Some(&al)).unwrap(), ssa);
}

/// A deliberately wrong allocation is caught by the allocated interpreter (the check has teeth).
#[test]
fn regalloc_check_detects_overlap() {
    let g = pressure(4);
    let mut env = Env::default();
    for k in 0..4 {
        env.set(Input::VertexAttr { location: k }, &[k + 10]);
    }
    let mut al = allocate(
        &g,
        &RegFile {
            num_regs: 16,
            reserved: vec![],
        },
    )
    .unwrap();
    al.reg[1] = al.reg[0]; // inputs 0 and 1 share a register while both are live
    assert_ne!(
        run(&g, &env, Some(&al)).unwrap(),
        run(&g, &env, None).unwrap()
    );
}
