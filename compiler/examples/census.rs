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
    let (f, coll) = lower::lower_collect(&e);
    let f = f.map_err(|e| ("?".into(), e.to_string()))?;
    let st = format!("{:?}", f.stage).to_lowercase();
    if !coll.is_empty() {
        // further refusals behind these are not meaningful (placeholders): report the lowering list only
        return Err((st, coll.join(" ;; ")));
    }
    let f = passes::optimise(&f).map_err(|e| (st.clone(), e.to_string()))?;
    if std::env::var("CENSUS_DUMP").is_ok() {
        // local inspection only (stderr): the IR of a recorded shader is never stored
        for (i, x) in f.insts.iter().enumerate() {
            eprintln!("{i}: {:?} {:?}", x.ty, x.op);
        }
    }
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
            // formats are not in the function: every attribute taken as float4 (the commonest recorded format)
            let l = vertex::Layout {
                attr_words: locs.iter().map(|&k| (k, 4)).collect(),
                ubo: true,
                ..Default::default()
            };
            vertex::select_vertex(&f, &l).map(|_| ())
        }
        Stage::Fragment => {
            if !f.insts.iter().any(|i| {
                matches!(
                    i.op,
                    Op::Input {
                        input: Input::Varying { .. },
                        ..
                    }
                )
            }) {
                isel::select_fragment(&f, isel::FragTarget::RAWTRI_GROWN).map(|_| ())
            } else {
                varying::select_pixel(&f).map(|_| ())
            }
        }
        _ => return Err((st, "not a vertex or fragment function".into())),
    };
    res.map(|_| st.clone()).map_err(|e| (st, e.to_string()))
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
