//! Dry census of one specialised Metal function: does smelt-shaderc accept it, and if not, the first refusal.
//! usage: census BLOB ENTRY [INDEX:MTLDATATYPE:HEX ...]
//! Prints one line: `ACCEPT <stage>` or `REFUSE <stage> <reason>`. The reason is the compiler's own refusal text;
//! callers keep only its operation name (compiler/tools/census.py). Nothing of the shader is printed.
use metal2vulkan_air::budget::{Budget, Meter};
use metal2vulkan_air::metal::DataType;
use metal2vulkan_air::{ConstValue, SpecRequest};
use smelt_shaderc::ir::{Input, Op, Stage};
use smelt_shaderc::{isel, lower, passes, varying, vertex};
use std::collections::BTreeMap;

/// -> (stage, every refusal found: lowering's instruction refusals, then selection's first)
fn run(
    blob: &[u8],
    entry: &str,
    consts: BTreeMap<u32, ConstValue>,
) -> Result<String, (String, String)> {
    let bc = lower::bitcode_of(blob, entry).map_err(|e| ("?".into(), format!("air: {e}")))?;
    let mut m = Meter::new(&Budget::default());
    let d = metal2vulkan_air::decode(bc, &mut m)
        .map_err(|e| ("?".into(), format!("air decode: {e:?}")))?;
    let r = SpecRequest {
        entry: entry.to_owned(),
        constants: consts,
        ..Default::default()
    };
    let e = metal2vulkan_air::specialize(d, &r, &mut m)
        .map_err(|e| ("?".into(), format!("air specialize: {e:?}")))?;
    if std::env::var("CENSUS_BUFW").is_ok() {
        // buffer slots the entry may store to (device space, access not read-only; argument buffers count as all)
        use metal2vulkan_air::abi::{AbiInt, Access, ParamRole};
        let mut t: Vec<String> = vec![];
        for p in e.ep.params.iter().filter(|p| !p.unused) {
            let (b, arg) = match &p.role {
                ParamRole::Buffer(b) => (b, false),
                ParamRole::ArgumentBuffer(b) => (b, true),
                _ => continue,
            };
            let w = arg || (b.access != Access::Read && format!("{:?}", b.space) == "Device");
            if w {
                t.push(match (b.location.index, b.location.count) {
                    (AbiInt::Const(i), AbiInt::Const(n)) => {
                        format!("{i}+{n}{}", if arg { "a" } else { "" })
                    }
                    _ => "?".into(),
                });
            }
        }
        eprintln!("BUFW {}", t.join(","));
    }
    if std::env::var("CENSUS_RTIN").is_ok() {
        // colour targets read in place, from the entry's AIR metadata (no lowering needed): "?" = index not constant
        let t: Vec<String> = e
            .ep
            .params
            .iter()
            .filter(|p| !p.unused)
            .filter_map(|p| match &p.role {
                metal2vulkan_air::abi::ParamRole::ColorInput { index, .. } => Some(match index {
                    metal2vulkan_air::abi::AbiInt::Const(k) => k.to_string(),
                    _ => "?".into(),
                }),
                _ => None,
            })
            .collect();
        eprintln!("RTIN {}", t.join(","));
    }
    let (f, coll) = lower::lower_collect(&e);
    let f = f.map_err(|e| ("?".into(), e.to_string()))?;
    let st = format!("{:?}", f.stage).to_lowercase();
    if !coll.is_empty() {
        if std::env::var("CENSUS_DUMP").is_ok() {
            // local inspection only (stderr), as below: the IR with placeholders where a refused instruction was
            if let Ok(g) = passes::optimise(&f) {
                for (i, x) in g.insts.iter().enumerate() {
                    eprintln!("{i}: {:?} {:?}", x.ty, x.op);
                }
            }
        }
        // further refusals behind these are not meaningful (placeholders): report the lowering list only
        return Err((st, coll.join(" ;; ")));
    }
    let f = passes::optimise(&f).map_err(|e| (st.clone(), e.to_string()))?;
    // every live operation without a measured hardware form, not the first alone (the dump below still shows the whole function)
    let soft: std::collections::BTreeSet<&str> = f.insts.iter().filter_map(|i| match i.op { Op::Soft(w, _) => Some(w.refusal()), _ => None }).collect();
    if std::env::var("CENSUS_DUMP").is_ok() {
        // local inspection only (stderr): the IR of a recorded shader is never stored
        for (i, x) in f.insts.iter().enumerate() {
            eprintln!("{i}: {:?} {:?}", x.ty, x.op);
        }
    }
    if std::env::var("CENSUS_SUM").is_ok() {
        // local inspection only (stderr): the sample-sum shape of a recorded shader is never stored
        eprintln!("{:?}", smelt_shaderc::isel::sample_sum(&f));
    }
    if std::env::var("CENSUS_SFORM").is_ok() {
        if let Some(r) = smelt_shaderc::isel::single_sample(&f) {
            eprintln!(
                "SINGLE {}",
                match r {
                    Ok(s) => format!("ok {s:?}"),
                    Err(e) => e.to_string(),
                }
            );
        }
        // the form of the texture samples (local census aid): distinct samples, LOD kind, coordinate source, result use
        use smelt_shaderc::ir::V;
        let mut groups: Vec<([V; 2], &'static str, u32)> = vec![];
        let mut res: Vec<V> = vec![];
        for (i, x) in f.insts.iter().enumerate() {
            if let Op::Sample {
                coord,
                lod,
                bias,
                texture,
                ..
            } = &x.op
            {
                let k = if lod.is_some() {
                    "explicit"
                } else if bias.is_some() {
                    "bias"
                } else {
                    "implicit"
                };
                if !groups
                    .iter()
                    .any(|g| g.0 == *coord && g.1 == k && g.2 == *texture)
                {
                    groups.push((*coord, k, *texture));
                }
                res.push(i as V);
            }
        }
        if !groups.is_empty() {
            let vary = |v: V| {
                matches!(
                    f.insts[v as usize].op,
                    Op::Input {
                        input: Input::Varying { .. },
                        ..
                    }
                )
            };
            let coord = if groups.iter().all(|g| vary(g.0[0]) && vary(g.0[1])) {
                "varying"
            } else {
                "computed"
            };
            let mut lods: Vec<&str> = groups.iter().map(|g| g.1).collect();
            lods.sort();
            lods.dedup();
            let mut tex: Vec<u32> = groups.iter().map(|g| g.2).collect();
            tex.sort();
            tex.dedup();
            let direct = f.insts.iter().all(|x| {
                x.op.operands().iter().all(|o| !res.contains(o))
                    || matches!(x.op, Op::Output { .. })
            });
            eprintln!(
                "SFORM n={} tex={} lod={} coord={} use={}",
                groups.len(),
                tex.len(),
                lods.join("+"),
                coord,
                if direct { "output" } else { "arith" }
            );
        }
    }
    if std::env::var("CENSUS_KEYS").is_ok() {
        let mut t: Vec<u32> = f
            .insts
            .iter()
            .filter_map(|i| match &i.op {
                Op::Input {
                    input: Input::ColorIn { target },
                    ..
                } => Some(*target),
                _ => None,
            })
            .collect();
        t.sort();
        t.dedup();
        eprintln!(
            "COLORIN {}",
            t.iter()
                .map(|x| x.to_string())
                .collect::<Vec<_>>()
                .join(",")
        );
    }
    // a program that is off by one step at most (isel::in_f32) is not counted: named, so that it can be
    if f.stage == Stage::Fragment && smelt_shaderc::isel::premul_flag_program(&f, &isel::ColourState { format: "BGRA8Unorm", blend: None, write_mask: 0xf, tile_word: 0 }).is_some() {
        return Err((st, "half arithmetic, ours in f32: off by at most one".into()));
    }
    if !soft.is_empty() {
        return Err((st, soft.into_iter().collect::<Vec<_>>().join(" ;; ")));
    }
    // CENSUS_DEADCOL = colour targets dead in every pass the pipeline is used in: their outputs are dropped
    let f = match std::env::var("CENSUS_DEADCOL") {
        Ok(d) if f.stage == Stage::Fragment => {
            let dead: Vec<u32> = d.split(',').filter_map(|x| x.parse().ok()).collect();
            let mut g = f.clone();
            for i in g.insts.iter_mut() {
                let d = matches!(&i.op, Op::Output { output: smelt_shaderc::ir::Output::Color { target }, .. } if dead.contains(target));
                if d {
                    // a dead constant in place of the output (indices stay)
                    i.op = Op::Const(vec![Some(0)]);
                    i.ty = smelt_shaderc::ir::Ty {
                        s: smelt_shaderc::ir::Scalar::I32,
                        lanes: 1,
                    };
                }
            }
            passes::optimise(&g).map_err(|e| (st.clone(), e.to_string()))?
        }
        _ => f,
    };
    // CENSUS_C0 = "FORMAT;WRITEMASK;off" or "FORMAT;WRITEMASK;srcRgb,dstRgb,srcA,dstA,opRgb,opA", then ";TILEWORD" (0 when left out):
    // colour 0 of the pipeline
    let c0s = std::env::var("CENSUS_C0").unwrap_or("BGRA8Unorm;15;off".into());
    let part: Vec<&str> = c0s.split(';').collect();
    let bf: Vec<u8> = part[2].split(',').filter_map(|x| x.parse().ok()).collect();
    let c0 = isel::ColourState {
        format: part[0],
        write_mask: part[1].parse().expect("write mask"),
        blend: match bf[..] {
            [src_rgb, dst_rgb, src_a, dst_a, op_rgb, op_a] => Some(isel::Blend { src_rgb, dst_rgb, src_a, dst_a, op_rgb, op_a }),
            _ => None,
        },
        tile_word: part.get(3).map_or(0, |x| x.parse().expect("tile word")),
    };
    let res = match f.stage {
        Stage::Vertex => {
            let mut locs: Vec<u32> = f
                .insts
                .iter()
                .filter_map(|i| match &i.op {
                    Op::Input {
                        input: Input::VertexAttr { location },
                        ..
                    } => Some(*location),
                    _ => None,
                })
                .collect();
            locs.sort();
            locs.dedup();
            // formats from the pipeline's vertex descriptor (CENSUS_VFMT = "loc=MTLVertexFormat,..."), else float4
            let fm: BTreeMap<u32, u32> = std::env::var("CENSUS_VFMT")
                .unwrap_or_default()
                .split(',')
                .filter_map(|x| {
                    let (l, f) = x.split_once('=')?;
                    Some((l.parse().ok()?, f.parse().ok()?))
                })
                .collect();
            let mut attr_words = vec![];
            let mut half_attrs = vec![];
            for &k in &locs {
                // bit-31 per-instance loads and the vertex_id mask (location 30) are not in the descriptor:
                // select_vertex binds them itself (VERTEX-NOTES state at handover 2026-12-17, note 2026-12-18)
                if passes::instance_attr(k).is_some()
                    || (k == smelt_shaderc::lower::MASK_LOCATION && !fm.contains_key(&k))
                {
                    continue;
                }
                let w = match fm.get(&k) {
                    None if fm.is_empty() => 4,
                    None => {
                        return Err((st, format!("attribute {k} not in the vertex descriptor")))
                    }
                    Some(28) => 1,
                    Some(29) => 2,
                    Some(30) => 3,
                    Some(31) => 4,
                    Some(25) | Some(27) => {
                        half_attrs.push(k);
                        if fm[&k] == 25 {
                            1
                        } else {
                            2
                        }
                    }
                    Some(f) => return Err((st, format!("vertex format {f}: not measured"))),
                };
                attr_words.push((k, w));
            }
            let l = vertex::Layout {
                attr_words,
                half_attrs,
                ubo: true,
                ..Default::default()
            };
            // CENSUS_LIVE = the varying keys the paired fragment reads ("|"-separated): unread outputs dropped first
            let f = match std::env::var("CENSUS_LIVE") {
                Ok(k) => vertex::drop_dead_varyings(
                    &f,
                    &k.split('|')
                        .filter(|x| !x.is_empty())
                        .map(String::from)
                        .collect::<Vec<_>>(),
                ),
                Err(_) => f,
            };
            vertex::select_vertex(&f, &l).map(|p| format!(" outputs={}", p.outputs))
        }
        Stage::Fragment => {
            if std::env::var("CENSUS_KEYS").is_ok() {
                let mut k: Vec<&str> = f
                    .insts
                    .iter()
                    .filter_map(|i| match &i.op {
                        Op::Input {
                            input: Input::Varying { key, .. },
                            ..
                        } => Some(key.as_str()),
                        _ => None,
                    })
                    .collect();
                k.sort();
                k.dedup();
                eprintln!("KEYS {}", k.join("|"));
            }
            if !f.insts.iter().any(|i| {
                matches!(
                    i.op,
                    Op::Input {
                        input: Input::Varying { .. },
                        ..
                    }
                )
            }) {
                isel::select_fragment_for(&f, isel::FragTarget::RAWTRI_GROWN, &c0).map(|_| String::new())
            } else {
                varying::select_pixel_for(&f, &c0).map(|_| String::new())
            }
        }
        _ => return Err((st, "not a vertex or fragment function".into())),
    };
    res.map(|x| format!("{st}{x}"))
        .map_err(|e| (st, e.to_string()))
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let blob = std::fs::read(&a[1]).expect("blob");
    let mut c = BTreeMap::new();
    for s in &a[3..] {
        let p: Vec<&str> = s.splitn(3, ':').collect();
        let (Ok(i), Ok(t)) = (p[0].parse::<u32>(), p[1].parse::<u32>()) else {
            continue;
        };
        let Ok(ty) = DataType::try_from(t) else {
            continue;
        };
        let bytes: Vec<u8> = (0..p[2].len() / 2)
            .map(|k| u8::from_str_radix(&p[2][2 * k..2 * k + 2], 16).unwrap_or(0))
            .collect();
        c.insert(
            i,
            ConstValue {
                ty,
                bytes: bytes.into(),
            },
        );
    }
    match run(&blob, &a[2], c) {
        Ok(st) => println!("ACCEPT {st}"),
        Err((st, r)) => println!("REFUSE {st} {}", r.replace('\n', " ")),
    }
}
