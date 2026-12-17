//! Local inspection only: print the specialised entry's AIR module text (stdout) and its in-place colour params.
//! usage: rtin_dump BLOB ENTRY [INDEX:MTLDATATYPE:HEX ...]
use metal2vulkan_air::budget::{Budget, Meter};
use metal2vulkan_air::metal::DataType;
use metal2vulkan_air::{ConstValue, SpecRequest};
use std::collections::BTreeMap;
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let blob = std::fs::read(&a[1]).expect("blob");
    let mut c = BTreeMap::new();
    for s in &a[3..] {
        let p: Vec<&str> = s.splitn(3, ':').collect();
        let (Ok(i), Ok(t)) = (p[0].parse::<u32>(), p[1].parse::<u32>()) else { continue };
        let Ok(ty) = DataType::try_from(t) else { continue };
        let bytes: Vec<u8> = (0..p[2].len() / 2).map(|k| u8::from_str_radix(&p[2][2 * k..2 * k + 2], 16).unwrap_or(0)).collect();
        c.insert(i, ConstValue { ty, bytes: bytes.into() });
    }
    let bc = smelt_shaderc::lower::bitcode_of(&blob, &a[2]).expect("air");
    let mut m = Meter::new(&Budget::default());
    let d = metal2vulkan_air::decode(bc, &mut m).expect("decode");
    let r = SpecRequest { entry: a[2].clone(), constants: c, ..Default::default() };
    let e = metal2vulkan_air::specialize(d, &r, &mut m).expect("spec");
    for p in &e.ep.params {
        if let metal2vulkan_air::abi::ParamRole::ColorInput { .. } = &p.role {
            println!(";RTIN param={} unused={} role={:?} ty={:?}", p.param, p.unused, p.role, p.ty);
        }
    }
    for o in &e.ep.outputs { println!(";OUT {:?}", o); }
    println!("{}", metal2vulkan_air::ir::print::print(&e.module));
}
