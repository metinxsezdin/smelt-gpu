//! Draw-side vertex attribute binding tests (`smelt_cmd::pds::bind_vertex_attrs`, `try_assemble`, `try_draw`,
//! `vertex_mask_words`): end-to-end `vertex_id` mask (`location 30`), `instance_id` per-instance bindings (`inst`),
//! multi-binding / multi-attribute layouts, named refusals, and word-for-word checks against `$SMELT_CMD_DATA`.

use smelt_cmd::pds::{
    bind_vertex_attrs, try_draw, validate_fetch, vertex_mask_words, Attr, AttrFormat, Binding, BoundVertexBuffer,
    DmaProgram, DrawPds, Dst, MaskBuffer, Op, VertexAttrDesc, VertexAttrReq, VertexBufferLayout, VertexDrawRange,
    VertexIndexRange, PDS_HEAP, SH_CODE, USC_HEAP, VS_CODE, VS_PRELOAD,
};
use smelt_cmd::snap::Snapshot;
use std::path::PathBuf;

const STREAM: u64 = 0xeb_0000_2000;
const VB0: u64 = 0x80_0037_2000;
const VB1: u64 = 0x80_0037_5000;
const MASK_VA: u64 = 0x80_4100_0000;
const RENDER_USC: u64 = 0xe0_0024_a000;
const TERM_VA: u64 = 0x80_0037_5190;

fn data_dir() -> Option<PathBuf> {
    let d = PathBuf::from(std::env::var_os("SMELT_CMD_DATA")?);
    d.join("cap4/out/v13_inst.va.ta3d").is_file().then_some(d)
}

fn rd(s: &Snapshot, a: u64, n: usize) -> Vec<u32> {
    let (bi, at) = s.find(a, n).unwrap_or_else(|| panic!("{a:#x} (+{n}) missing"));
    s.bufs[bi].words[at..at + n].to_vec()
}

fn check_capture(
    dir: &PathBuf,
    rel: &str,
    reqs: &[VertexAttrReq],
    descs: &[VertexAttrDesc],
    layouts: &[VertexBufferLayout],
    bound: &[BoundVertexBuffer],
    range: VertexDrawRange,
) {
    let snap = Snapshot::load_va(&dir.join(rel)).unwrap();
    let st = rd(&snap, STREAM, 40);
    let i = st.iter().position(|&w| w == 0x1000_1da8).unwrap_or_else(|| panic!("{rel}: no vs_code in stream"));
    let w23 = st[i + 1];
    let vs_off = st[i + 2];
    let vs_words = ((w23 >> 1) & 0x1ff) as usize * 4;
    let gd = rd(&snap, PDS_HEAP + vs_off as u64, vs_words - VS_PRELOAD);
    let gc = rd(&snap, PDS_HEAP + VS_CODE as u64, 16);
    let u_pos = gc.iter().position(|&w| matches!(Op::decode(w), Some(Op::Dout { dst: Dst::U, .. }))).unwrap();
    let Some(Op::Dout { src0: uq, .. }) = Op::decode(gc[u_pos]) else { unreachable!() };
    let usc_vs = USC_HEAP + ((gd[2 * uq as usize - VS_PRELOAD] as u64) << 2);
    let vs_hi = gd[2 * uq as usize + 1 - VS_PRELOAD];

    let out = bind_vertex_attrs(reqs, descs, layouts, bound, None, range, usc_vs, vs_hi)
        .unwrap_or_else(|e| panic!("{rel}: {e}"));
    assert_eq!(out.code_vs, gc[..out.code_vs.len()], "{rel}: code_vs");
    assert_eq!(out.data_vs, gd[..out.data_vs.len()], "{rel}: data_vs");
    assert!(gd[out.data_vs.len()..].iter().all(|&w| w == 0), "{rel}: trailing padding not zero");
    assert_eq!(out.vs_words, vs_words, "{rel}: vs_words");
    assert_eq!(out.vdm_w23_inputs, w23 >> 22, "{rel}: w23 inputs");
}

#[test]
fn bind_vertex_attrs_matches_captures() {
    let Some(d) = data_dir() else {
        eprintln!("SMELT_CMD_DATA not set: skipped");
        return;
    };
    let r3 = VertexDrawRange {
        indices: VertexIndexRange::Direct { first_vertex: 0, vertex_count: 3 },
        first_instance: 0,
        instance_count: 1,
    };
    let b0 = |size| BoundVertexBuffer { buffer_index: 0, addr: VB0, size };
    let b1 = |size| BoundVertexBuffer { buffer_index: 1, addr: VB1, size };

    // v07 (vec3), v08 (vec4), v09 (loc 1), v10 (offset 8), v11 (two vec2 packed into 4-word fetch)
    check_capture(
        &d,
        "cap4/out/v07_vec3.va.ta3d",
        &[VertexAttrReq::Vertex { location: 0, ao: 0, words: 3, half: false }],
        &[VertexAttrDesc { location: 0, buffer_index: 0, offset: 0, format: AttrFormat::F32x3 }],
        &[VertexBufferLayout { buffer_index: 0, stride: 12, step_rate: 1, inst: false }],
        &[b0(36)],
        r3,
    );
    check_capture(
        &d,
        "cap4/out/v08_vec4.va.ta3d",
        &[VertexAttrReq::Vertex { location: 0, ao: 0, words: 4, half: false }],
        &[VertexAttrDesc { location: 0, buffer_index: 0, offset: 0, format: AttrFormat::F32x4 }],
        &[VertexBufferLayout { buffer_index: 0, stride: 16, step_rate: 1, inst: false }],
        &[b0(48)],
        r3,
    );
    check_capture(
        &d,
        "cap4/out/v10_off8.va.ta3d",
        &[VertexAttrReq::Vertex { location: 0, ao: 0, words: 2, half: false }],
        &[VertexAttrDesc { location: 0, buffer_index: 0, offset: 8, format: AttrFormat::F32x2 }],
        &[VertexBufferLayout { buffer_index: 0, stride: 16, step_rate: 1, inst: false }],
        &[b0(48)],
        r3,
    );
    // v12_bind2: two per-vertex bindings
    check_capture(
        &d,
        "cap4/out/v12_bind2.va.ta3d",
        &[
            VertexAttrReq::Vertex { location: 0, ao: 0, words: 2, half: false },
            VertexAttrReq::Vertex { location: 1, ao: 2, words: 2, half: false },
        ],
        &[
            VertexAttrDesc { location: 0, buffer_index: 0, offset: 0, format: AttrFormat::F32x2 },
            VertexAttrDesc { location: 1, buffer_index: 1, offset: 0, format: AttrFormat::F32x2 },
        ],
        &[
            VertexBufferLayout { buffer_index: 0, stride: 8, step_rate: 1, inst: false },
            VertexBufferLayout { buffer_index: 1, stride: 8, step_rate: 1, inst: false },
        ],
        &[b0(24), b1(24)],
        r3,
    );
    // v13_inst: per-instance binding (bit 15 = inst)
    check_capture(
        &d,
        "cap4/out/v13_inst.va.ta3d",
        &[VertexAttrReq::Vertex { location: 0, ao: 0, words: 2, half: false }],
        &[VertexAttrDesc { location: 0, buffer_index: 0, offset: 0, format: AttrFormat::F32x2 }],
        &[VertexBufferLayout { buffer_index: 0, stride: 8, step_rate: 1, inst: true }],
        &[b0(24)],
        r3,
    );
    // cap5 o14_v4b2, o16_v3b2: two bindings (vec4/vec3 + vec2)
    check_capture(
        &d,
        "cap5/out/o14_v4b2.va.ta3d",
        &[
            VertexAttrReq::Vertex { location: 0, ao: 0, words: 4, half: false },
            VertexAttrReq::Vertex { location: 1, ao: 4, words: 2, half: false },
        ],
        &[
            VertexAttrDesc { location: 0, buffer_index: 0, offset: 0, format: AttrFormat::F32x4 },
            VertexAttrDesc { location: 1, buffer_index: 1, offset: 0, format: AttrFormat::F32x2 },
        ],
        &[
            VertexBufferLayout { buffer_index: 0, stride: 16, step_rate: 1, inst: false },
            VertexBufferLayout { buffer_index: 1, stride: 8, step_rate: 1, inst: false },
        ],
        &[b0(48), b1(24)],
        r3,
    );
    check_capture(
        &d,
        "cap5/out/o16_v3b2.va.ta3d",
        &[
            VertexAttrReq::Vertex { location: 0, ao: 0, words: 3, half: false },
            VertexAttrReq::Vertex { location: 1, ao: 3, words: 2, half: false },
        ],
        &[
            VertexAttrDesc { location: 0, buffer_index: 0, offset: 0, format: AttrFormat::F32x3 },
            VertexAttrDesc { location: 1, buffer_index: 1, offset: 0, format: AttrFormat::F32x2 },
        ],
        &[
            VertexBufferLayout { buffer_index: 0, stride: 12, step_rate: 1, inst: false },
            VertexBufferLayout { buffer_index: 1, stride: 8, step_rate: 1, inst: false },
        ],
        &[b0(36), b1(24)],
        r3,
    );
    // cap8 b_add1: 1 binding, 3 non-contiguous fetches (ao 0/5/7, non-zero offsets, vdm_w23_inputs = 4)
    check_capture(
        &d,
        "cap8/out/b_add1.va.ta3d",
        &[
            VertexAttrReq::Vertex { location: 0, ao: 0, words: 4, half: false },
            VertexAttrReq::Vertex { location: 1, ao: 5, words: 1, half: false },
            VertexAttrReq::Vertex { location: 2, ao: 7, words: 1, half: false },
        ],
        &[
            VertexAttrDesc { location: 0, buffer_index: 0, offset: 0, format: AttrFormat::F32x4 },
            VertexAttrDesc { location: 1, buffer_index: 0, offset: 0x14, format: AttrFormat::F32 },
            VertexAttrDesc { location: 2, buffer_index: 0, offset: 0x1c, format: AttrFormat::F32 },
        ],
        &[VertexBufferLayout { buffer_index: 0, stride: 32, step_rate: 1, inst: false }],
        &[b0(96)],
        r3,
    );
    // cap17 b06_w2: 2 bindings (F32x2 + F32)
    if d.join("cap17/blind/out/b06_w2.va.ta3d").is_file() {
        check_capture(
            &d,
            "cap17/blind/out/b06_w2.va.ta3d",
            &[
                VertexAttrReq::Vertex { location: 0, ao: 0, words: 2, half: false },
                VertexAttrReq::Vertex { location: 1, ao: 2, words: 1, half: false },
            ],
            &[
                VertexAttrDesc { location: 0, buffer_index: 0, offset: 0, format: AttrFormat::F32x2 },
                VertexAttrDesc { location: 1, buffer_index: 1, offset: 0, format: AttrFormat::F32 },
            ],
            &[
                VertexBufferLayout { buffer_index: 0, stride: 8, step_rate: 1, inst: false },
                VertexBufferLayout { buffer_index: 1, stride: 4, step_rate: 1, inst: false },
            ],
            &[b0(24), b1(36)],
            r3,
        );
    }
}

#[test]
fn vertex_id_mask_binding_and_words() {
    let mw = vertex_mask_words(6);
    assert_eq!(mw.len(), 24);
    let f = |x: f32| x.to_bits();
    // i = 0..4 repeating pattern
    assert_eq!(&mw[0..4], &[f(1.0), f(1.0), f(0.0), f(0.0)]);
    assert_eq!(&mw[4..8], &[f(0.0), f(1.0), f(1.0), f(0.0)]);
    assert_eq!(&mw[8..12], &[f(1.0), f(0.0), f(0.0), f(1.0)]);
    assert_eq!(&mw[12..16], &[f(0.0), f(0.0), f(1.0), f(1.0)]);
    assert_eq!(&mw[16..20], &mw[0..4]);

    let out = bind_vertex_attrs(
        &[
            VertexAttrReq::VertexMask { ao: 2, words: 4 },
            VertexAttrReq::Vertex { location: 0, ao: 0, words: 2, half: false },
        ],
        &[VertexAttrDesc { location: 0, buffer_index: 0, offset: 0, format: AttrFormat::F32x2 }],
        &[VertexBufferLayout { buffer_index: 0, stride: 8, step_rate: 1, inst: false }],
        &[BoundVertexBuffer { buffer_index: 0, addr: VB0, size: 48 }],
        Some(MaskBuffer { addr: MASK_VA, size: 96 }),
        VertexDrawRange {
            indices: VertexIndexRange::Direct { first_vertex: 3, vertex_count: 3 },
            first_instance: 0,
            instance_count: 1,
        },
        USC_HEAP + 0x24_9480,
        0,
    )
    .unwrap();
    // User binding 0 first, mask binding 1 second; both per-vertex
    assert_eq!(out.bindings.len(), 2);
    assert_eq!(out.bindings[0], Binding { stride: 8, addr: VB0, size: 48, inst: false });
    assert_eq!(out.bindings[1], Binding { stride: 16, addr: MASK_VA, size: 96, inst: false });
    assert_eq!(out.attrs[0], Attr { binding: 0, off: 0, ao: 0, n: 2 });
    assert_eq!(out.attrs[1], Attr { binding: 1, off: 0, ao: 2, n: 4 });
    assert_eq!(out.vdm_w23_inputs, 3);
    assert_eq!(out.vs_words, 24);
    assert_eq!(out.code_vs.len(), 3);
    assert!(matches!(Op::decode(out.code_vs[0]), Some(Op::Fetch { inst: false, .. })));
    assert!(matches!(Op::decode(out.code_vs[1]), Some(Op::Fetch { inst: false, .. })));
    assert!(matches!(Op::decode(out.code_vs[2]), Some(Op::Dout { dst: Dst::U, end: true, cc: true, .. })));

    // Verify DrawPds::try_draw accepts the produced bindings/attrs
    let dp = try_draw(&DrawPds {
        vs_usc: USC_HEAP + 0x24_9480,
        vs_hi: 0,
        vb: Some((out.bindings, out.attrs)),
        fs_dmas: None,
        fs_usc: None,
        sh_dmas: vec![(VB1, 2, 2)],
        sh_usc: None,
        render_usc: RENDER_USC,
        term: TERM_VA,
    })
    .unwrap();
    assert_eq!(dp.code_vs, out.code_vs);
    assert_eq!(dp.vs_words, out.vs_words);
}

#[test]
fn instance_id_attr_binding_and_last_bit() {
    // Two per-instance attributes from buffer 1 (f32 + half4) alongside user pos from buffer 0, passed out of order.
    let out = bind_vertex_attrs(
        &[
            VertexAttrReq::Instance {
                buffer_binding: 1,
                stride: 48,
                offset: 32,
                half: true,
                ao: 4,
                words: 2,
                bit16_id: true,
            },
            VertexAttrReq::Vertex { location: 0, ao: 0, words: 4, half: false },
            VertexAttrReq::Instance {
                buffer_binding: 1,
                stride: 48,
                offset: 16,
                half: false,
                ao: 6,
                words: 2,
                bit16_id: true,
            },
        ],
        &[VertexAttrDesc { location: 0, buffer_index: 0, offset: 0, format: AttrFormat::F32x4 }],
        &[VertexBufferLayout { buffer_index: 0, stride: 16, step_rate: 1, inst: false }],
        &[
            BoundVertexBuffer { buffer_index: 0, addr: VB0, size: 48 },
            BoundVertexBuffer { buffer_index: 1, addr: VB1, size: 96 },
        ],
        None,
        VertexDrawRange {
            indices: VertexIndexRange::Indexed { min_index: 0, max_index: 2 },
            first_instance: 0,
            instance_count: 2,
        },
        USC_HEAP + 0x24_9480,
        0,
    )
    .unwrap();
    // Deduplicated to 2 bindings (0 = user per-vertex, 1 = instance rate)
    assert_eq!(out.bindings.len(), 2);
    assert!(!out.bindings[0].inst);
    assert!(out.bindings[1].inst);
    assert_eq!(out.bindings[1].stride, 48);
    assert_eq!(out.attrs.len(), 3);
    assert_eq!(out.vdm_w23_inputs, 4); // max(ao+n) = 8 -> ceil(8/2) = 4
    // Fetch 0 is per-vertex, fetches 1 & 2 are per-instance (bit 15 set).
    assert!(matches!(Op::decode(out.code_vs[0]), Some(Op::Fetch { inst: false, .. })));
    assert!(matches!(Op::decode(out.code_vs[1]), Some(Op::Fetch { inst: true, .. })));
    assert!(matches!(Op::decode(out.code_vs[2]), Some(Op::Fetch { inst: true, .. })));

    // Verify DmaProgram::assemble sets DMA `last` (bit 31) ONLY on the final emitted fetch even when `ats` is unordered.
    let bs = vec![
        Binding { stride: 16, addr: VB0, size: 48, inst: false },
        Binding { stride: 48, addr: VB1, size: 96, inst: true },
    ];
    let ats = vec![
        Attr { binding: 1, off: 0, ao: 4, n: 2 },
        Attr { binding: 0, off: 0, ao: 0, n: 4 },
    ];
    let (code, data) = DmaProgram {
        preload: VS_PRELOAD,
        write: None,
        fetch: Some((bs, ats)),
        dmas: vec![],
        usc: Some((USC_HEAP + 0x24_9480, 0)),
    }
    .try_assemble()
    .unwrap();
    let Some(Op::Fetch { ctrl: c0, inst: i0, .. }) = Op::decode(code[0]) else { panic!() };
    let Some(Op::Fetch { ctrl: c1, inst: i1, .. }) = Op::decode(code[1]) else { panic!() };
    assert!((i0, i1) == (false, true));
    let w_c0 = data[2 * c0 as usize - VS_PRELOAD];
    let w_c1 = data[2 * c1 as usize - VS_PRELOAD];
    assert_eq!(w_c0 >> 31, 0, "first emitted fetch must not have last bit set");
    assert_eq!(w_c1 >> 31, 1, "last emitted fetch must have last bit set");

    // 16-bit instance_id boundary: 65536 allowed, 65537 refused
    let ok_max = bind_vertex_attrs(
        &[VertexAttrReq::Instance {
            buffer_binding: 0,
            stride: 16,
            offset: 0,
            half: false,
            ao: 0,
            words: 4,
            bit16_id: true,
        }],
        &[],
        &[],
        &[BoundVertexBuffer { buffer_index: 0, addr: VB0, size: 16 * 65536 }],
        None,
        VertexDrawRange {
            indices: VertexIndexRange::Direct { first_vertex: 0, vertex_count: 3 },
            first_instance: 0,
            instance_count: 65536,
        },
        USC_HEAP + 0x24_9480,
        0,
    );
    assert!(ok_max.is_ok(), "{ok_max:?}");
}

#[test]
fn unmeasured_vertex_bindings_are_refused_by_name() {
    let base_range = VertexDrawRange {
        indices: VertexIndexRange::Direct { first_vertex: 0, vertex_count: 3 },
        first_instance: 0,
        instance_count: 1,
    };
    let pos_req = VertexAttrReq::Vertex { location: 0, ao: 0, words: 4, half: false };
    let pos_desc = VertexAttrDesc { location: 0, buffer_index: 0, offset: 0, format: AttrFormat::F32x4 };
    let pos_lay = VertexBufferLayout { buffer_index: 0, stride: 16, step_rate: 1, inst: false };
    let pos_buf = BoundVertexBuffer { buffer_index: 0, addr: VB0, size: 48 };
    let usc = USC_HEAP + 0x24_9480;

    // 1. Empty requirements
    assert!(bind_vertex_attrs(&[], &[], &[], &[], None, base_range, usc, 0).unwrap_err().contains("0 attributes"));

    // 2. 3 bindings (user + mask + instance) -> refused
    let err = bind_vertex_attrs(
        &[
            pos_req,
            VertexAttrReq::VertexMask { ao: 4, words: 4 },
            VertexAttrReq::Instance {
                buffer_binding: 1,
                stride: 16,
                offset: 0,
                half: false,
                ao: 8,
                words: 4,
                bit16_id: false,
            },
        ],
        &[pos_desc],
        &[pos_lay],
        &[pos_buf, BoundVertexBuffer { buffer_index: 1, addr: VB1, size: 16 }],
        Some(MaskBuffer { addr: MASK_VA, size: 48 }),
        base_range,
        usc,
        0,
    )
    .unwrap_err();
    assert!(err.contains("3 vertex bindings"), "{err}");

    // 3. Unmeasured attribute format
    let err = bind_vertex_attrs(
        &[pos_req],
        &[VertexAttrDesc { location: 0, buffer_index: 0, offset: 0, format: AttrFormat::Unmeasured("R8G8B8A8_UNORM") }],
        &[pos_lay],
        &[pos_buf],
        None,
        base_range,
        usc,
        0,
    )
    .unwrap_err();
    assert!(err.contains("R8G8B8A8_UNORM"), "{err}");

    // 4. Missing attribute location
    let err = bind_vertex_attrs(&[pos_req], &[], &[pos_lay], &[pos_buf], None, base_range, usc, 0).unwrap_err();
    assert!(err.contains("location 0 missing"), "{err}");

    // 5. Missing mask buffer
    let err = bind_vertex_attrs(
        &[VertexAttrReq::VertexMask { ao: 0, words: 4 }],
        &[],
        &[],
        &[],
        None,
        base_range,
        usc,
        0,
    )
    .unwrap_err();
    assert!(err.contains("mask buffer"), "{err}");

    // 6. Stride 0 and unaligned stride
    for bad_stride in [0, 6] {
        let err = bind_vertex_attrs(
            &[VertexAttrReq::Vertex { location: 0, ao: 0, words: 1, half: false }],
            &[VertexAttrDesc { location: 0, buffer_index: 0, offset: 0, format: AttrFormat::F32 }],
            &[VertexBufferLayout { buffer_index: 0, stride: bad_stride, step_rate: 1, inst: false }],
            &[BoundVertexBuffer { buffer_index: 0, addr: VB0, size: 48 }],
            None,
            base_range,
            usc,
            0,
        )
        .unwrap_err();
        assert!(err.contains("stride"), "{err}");
    }

    // 7. Unaligned offset & offset exceeding stride
    let err = bind_vertex_attrs(
        &[VertexAttrReq::Vertex { location: 0, ao: 0, words: 1, half: true }],
        &[VertexAttrDesc { location: 0, buffer_index: 0, offset: 2, format: AttrFormat::F16x2 }],
        &[VertexBufferLayout { buffer_index: 0, stride: 8, step_rate: 1, inst: false }],
        &[BoundVertexBuffer { buffer_index: 0, addr: VB0, size: 24 }],
        None,
        base_range,
        usc,
        0,
    )
    .unwrap_err();
    assert!(err.contains("byte offset 2"), "{err}");

    let err = bind_vertex_attrs(
        &[pos_req],
        &[VertexAttrDesc { location: 0, buffer_index: 0, offset: 8, format: AttrFormat::F32x4 }],
        &[pos_lay],
        &[pos_buf],
        None,
        base_range,
        usc,
        0,
    )
    .unwrap_err();
    assert!(err.contains("exceed binding 0 stride 16"), "{err}");

    // 8. Step rate 0 and > 1
    for (inst, rate) in [(false, 0), (true, 2)] {
        let err = bind_vertex_attrs(
            &[pos_req],
            &[pos_desc],
            &[VertexBufferLayout { buffer_index: 0, stride: 16, step_rate: rate, inst }],
            &[pos_buf],
            None,
            base_range,
            usc,
            0,
        )
        .unwrap_err();
        assert!(err.contains("step rate"), "{err}");
    }

    // 9. firstInstance != 0 with instanced fetch
    let err = bind_vertex_attrs(
        &[VertexAttrReq::Instance {
            buffer_binding: 0,
            stride: 16,
            offset: 0,
            half: false,
            ao: 0,
            words: 4,
            bit16_id: false,
        }],
        &[],
        &[],
        &[BoundVertexBuffer { buffer_index: 0, addr: VB0, size: 64 }],
        None,
        VertexDrawRange { first_instance: 1, instance_count: 1, ..base_range },
        usc,
        0,
    )
    .unwrap_err();
    assert!(err.contains("firstInstance"), "{err}");

    // 10. 16-bit instance_id > 65536
    let err = bind_vertex_attrs(
        &[VertexAttrReq::Instance {
            buffer_binding: 0,
            stride: 16,
            offset: 0,
            half: false,
            ao: 0,
            words: 4,
            bit16_id: true,
        }],
        &[],
        &[],
        &[BoundVertexBuffer { buffer_index: 0, addr: VB0, size: 16 * 65537 }],
        None,
        VertexDrawRange { first_instance: 0, instance_count: 65537, ..base_range },
        usc,
        0,
    )
    .unwrap_err();
    assert!(err.contains("65536"), "{err}");

    // 11. Negative indexed vertex range & buffer too small
    let err = bind_vertex_attrs(
        &[pos_req],
        &[pos_desc],
        &[pos_lay],
        &[pos_buf],
        None,
        VertexDrawRange {
            indices: VertexIndexRange::Indexed { min_index: -1, max_index: 2 },
            first_instance: 0,
            instance_count: 1,
        },
        usc,
        0,
    )
    .unwrap_err();
    assert!(err.contains("negative"), "{err}");

    let err = bind_vertex_attrs(
        &[pos_req],
        &[pos_desc],
        &[pos_lay],
        &[BoundVertexBuffer { buffer_index: 0, addr: VB0, size: 32 }],
        None,
        base_range,
        usc,
        0,
    )
    .unwrap_err();
    assert!(err.contains("smaller than 48"), "{err}");

    // 12. R >= 32 and overlapping registers and unused binding
    let err = validate_fetch(
        &[Binding { stride: 16, addr: VB0, size: 48, inst: false }],
        &[Attr { binding: 0, off: 0, ao: 30, n: 4 }],
    )
    .unwrap_err();
    assert!(err.contains("R >= 32"), "{err}");

    let err = validate_fetch(
        &[Binding { stride: 16, addr: VB0, size: 48, inst: false }],
        &[Attr { binding: 0, off: 0, ao: 0, n: 2 }, Attr { binding: 0, off: 8, ao: 1, n: 2 }],
    )
    .unwrap_err();
    assert!(err.contains("overlap"), "{err}");

    let err = validate_fetch(
        &[
            Binding { stride: 16, addr: VB0, size: 48, inst: false },
            Binding { stride: 16, addr: VB1, size: 48, inst: false },
        ],
        &[Attr { binding: 0, off: 0, ao: 0, n: 4 }],
    )
    .unwrap_err();
    assert!(err.contains("no attributes"), "{err}");

    // 13. PDS fetch 4-bit register index overflow (many offset fetches)
    let err = DmaProgram {
        preload: VS_PRELOAD,
        write: None,
        fetch: Some((
            vec![Binding { stride: 32, addr: VB0, size: 96, inst: false }],
            vec![
                Attr { binding: 0, off: 4, ao: 0, n: 1 },
                Attr { binding: 0, off: 8, ao: 1, n: 1 },
                Attr { binding: 0, off: 12, ao: 2, n: 1 },
                Attr { binding: 0, off: 16, ao: 3, n: 1 },
                Attr { binding: 0, off: 20, ao: 4, n: 1 },
                Attr { binding: 0, off: 24, ao: 5, n: 1 },
            ],
        )),
        dmas: vec![],
        usc: Some((usc, 0)),
    }
    .try_assemble()
    .unwrap_err();
    assert!(err.contains("overflow"), "{err}");
    let _ = SH_CODE - VS_CODE;
}
