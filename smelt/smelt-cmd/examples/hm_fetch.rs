//! hm_fetch: our vertex PDS program (pds.rs DmaProgram) for the hm pair's fetch (one binding, stride 32: float4 at
//! +0 -> ao 0, half4 at +24 -> ao 4) and the vertex USC start; prints code and data to compare with HM1's.
use smelt_cmd::pds::{Attr, Binding, DmaProgram, VS_PRELOAD};
fn main() {
    let p = DmaProgram {
        preload: VS_PRELOAD,
        write: None,
        fetch: Some((
            vec![Binding {
                stride: 32,
                addr: 0x80_0037_3000,
                size: 0x60,
                inst: false,
            }],
            vec![
                Attr {
                    binding: 0,
                    off: 0,
                    ao: 0,
                    n: 4,
                },
                Attr {
                    binding: 0,
                    off: 24,
                    ao: 4,
                    n: 2,
                },
            ],
        )),
        dmas: vec![],
        usc: Some((0xe0_0024_9480, 2)),
    };
    let (code, data) = p.assemble();
    println!("code {:08x?}\ndata {:08x?}", code, data);
}
