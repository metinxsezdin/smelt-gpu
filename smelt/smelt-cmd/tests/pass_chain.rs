//! The whole chain `passes::build_with_pass` (single-target build + pass) against batch 19 (fulllog captures of the
//! four M0 pass shapes, 32/64/128): the 3D command, the three PDS data blocks and the end-of-tile program compared
//! word for word. Needs $SMELT_PASS19 = SP/cap19/out (vendor data, never in the repository); skipped otherwise.
//! Inputs taken from the capture (allocator choices): PDS data offsets, the USC word, the constants address, the
//! geometry context. Clear values are not scored (captri's values are input).

use smelt_cmd::passes::{build_with_pass, AttFormat, Attachment, LoadOp, PassPlaces, EOT_USC_VA};
use smelt_cmd::snap::Snapshot;
use smelt_cmd::{Desc, Format, Target, Tiling};
use std::path::PathBuf;

fn att(format: AttFormat, load: LoadOp, memoryless: bool) -> Attachment {
    Attachment { format, load, store: !memoryless, memoryless, clear: [0; 2] }
}

fn rd(s: &Snapshot, a: u64, n: usize) -> Vec<u32> {
    s.find(a, n).map(|(i, k)| s.bufs[i].words[k..k + n].to_vec()).unwrap_or_default()
}

#[test]
fn pass_chain_against_cap19() {
    let Some(dir) = std::env::var_os("SMELT_PASS19").map(PathBuf::from) else {
        eprintln!("SKIP: set SMELT_PASS19 to SP/cap19/out");
        return;
    };
    use AttFormat::*;
    use LoadOp::*;
    let a = |l| vec![att(Bgra8, l, false), att(Rgba16f, Clear, true)];
    let bsh = |l| vec![att(Bgra8, l, false), att(Rgba16f, Clear, true), att(R32f, Clear, true)];
    let dsh = vec![att(Rgba16f, Clear, false), att(Rgba16f, Clear, true), att(R32f, Clear, true)];
    let csh = vec![att(Rgba16f, Load, false), att(Rgba16f, Clear, true)];
    let runs: Vec<(&str, u32, Vec<Attachment>)> = vec![
        ("single_32", 32, vec![att(Rgba8, Clear, false)]),
        ("single_128", 128, vec![att(Rgba8, Clear, false)]),
        ("A_bgra8_mh_32", 32, a(Clear)), ("A_bgra8_mh_64", 64, a(Clear)), ("A_bgra8_mh_128", 128, a(Clear)),
        ("B_bgra8ld_mh_mr_32", 32, bsh(Load)), ("B_bgra8ld_mh_mr_64", 64, bsh(Load)), ("B_bgra8ld_mh_mr_128", 128, bsh(Load)),
        ("B_clear_32", 32, bsh(Clear)), ("B_premul_32", 32, bsh(Load)),
        ("C_hld_mh_32", 32, csh.clone()), ("C_hld_mh_128", 128, csh),
        ("D_h_mh_mr_32", 32, dsh.clone()), ("D_h_mh_mr_64", 64, dsh.clone()), ("D_h_mh_mr_128", 128, dsh),
        ("B_add_r32_32", 32, { let mut v = bsh(Clear); v[2].store = true; v[2].memoryless = false; v }),
        ("B_add_r32_128", 128, { let mut v = bsh(Clear); v[2].store = true; v[2].memoryless = false; v }),
    ];
    let (mut right, mut total, mut refused) = (0, 0, Vec::new());
    for (run, size, atts) in runs {
        let tr = Snapshot::load_capture(&dir, run).unwrap_or_else(|e| panic!("{run}: {e}"));
        let t3 = &tr.parts["3D"];
        let fmt = if atts[0].format == Bgra8 { Format::Bgra8 } else { Format::Rgba8 };
        let mut d = Desc::new(Target { width: size, height: size, tiling: Tiling::Optimal, format: fmt });
        let heap = d.programs.pds_heap;
        let (r, bgo, eo) = (t3[0x54 / 4], t3[0x1d0 / 4], t3[0x1e8 / 4]);
        let rdata = rd(&tr, heap + r as u64, 12);
        d.layout.consts = (rdata[4] as u64 | (rdata[5] as u64) << 32) - if atts.len() == 1 { 0x1c0 } else { 0x1d0 };
        let usc_word = rd(&tr, heap + bgo as u64 + 0x20, 1).first().copied().unwrap_or(0);
        let pl = PassPlaces { render_data: r, bg_data: bgo, eot_data: eo, usc_word };
        let b = match build_with_pass(&d, &tr.parts["ctxG"], 0, &atts, &pl, None) {
            Ok(b) => b,
            Err(e) => {
                println!("REFUSED {run}: {e:?}");
                refused.push(run);
                continue;
            }
        };
        let mut wrong = Vec::new();
        let mut cmp = |what: &str, got: &[u32], want: &[u32]| {
            for (i, (g, w)) in got.iter().zip(want).enumerate() {
                total += 1;
                if g == w { right += 1 } else { wrong.push(format!("{what} +{:#x} got {g:08x} want {w:08x}", 4 * i)) }
            }
            if want.len() < got.len() { wrong.push(format!("{what}: capture too short")) }
        };
        cmp("3D", &b.d3.words, t3);
        for p in &b.mem {
            let pds = p.va >= heap + 0x1f000 && p.va < heap + 0x20000 && [r, bgo, eo].contains(&((p.va - heap) as u32));
            if pds || p.va == EOT_USC_VA {
                cmp(p.block.name, &p.block.words, &rd(&tr, p.va, p.block.words.len()));
            }
        }
        println!("{run}: {} wrong", wrong.len());
        for w in &wrong {
            println!("  {w}");
        }
    }
    println!("PASS CHAIN cap19: {right} / {total} words right, refused {refused:?}");
}
