//! Several draws in one render pass: VDM control stream, per-draw PDS data blocks, PPP states, draw and index records,
//! scissor / viewport changes and the term block (pvr/DRAWS-NOTES.md section 2, rules 1-10). Port of
//! pvr/tools/mkdraws.py `layout()`; checked word for word against the cap4 and cap11 captures (tests/draws.rs).
//! Program code is not here: the PDS code offsets and USC entry points are inputs ([`Programs`]).

/// One draw. `push` = the 7 vertex push-constant words (v[3], n), `colour` = the 4 fragment push words.
#[derive(Clone, Debug, PartialEq)]
pub struct DrawIn {
    pub push: [u32; 7],
    pub colour: [u32; 4],
    pub count: u32,
    /// firstVertex (non-indexed) or firstIndex (indexed).
    pub first: u32,
    pub index: Option<Index>,
    /// New scissor before this draw (draw 0: None = whole target). Persists until changed.
    pub scissor: Option<Rect>,
    /// New viewport before this draw (draw 0: None = whole target). Persists until changed.
    pub viewport: Option<Rect>,
    /// vertexOffset of an indexed draw (draw record word 3).
    pub vertex_offset: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Index {
    pub va: u64,
    /// 16 or 32.
    pub bits: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

/// Addresses and program operands the layout needs (all captures: the vendor values below).
#[derive(Clone, Copy, Debug)]
pub struct Programs {
    /// Constants buffer (push blocks, states, records, term).
    pub consts: u64,
    /// PDS data area.
    pub pds_data: u64,
    /// Shared ("once per draw") PDS code word of the stream (code >> 4), vertex code word (0x10000000 | code >> 4).
    pub sh_code: u32,
    pub vs_code: u32,
    /// USC entries: vertex, shared, per-draw fragment, per-render (eor).
    pub usc_vs: u64,
    pub usc_sh: u64,
    pub usc_frag: u64,
    pub usc_eor: u64,
    pub width: u32,
    pub height: u32,
    pub clear: u32,
    pub eot_word: u32,
}

impl Programs {
    /// The captri / rawtri 32x32 values (mkown.py).
    pub fn vendor32() -> Programs {
        Programs {
            consts: 0x80_0037_5000,
            pds_data: 0xda_0001_f000,
            sh_code: 0x1db0,
            vs_code: 0x1000_1da8,
            usc_vs: 0xe0_0024_9480,
            usc_sh: 0xe0_0024_9580,
            usc_frag: 0xe0_0024_9680,
            usc_eor: 0xe0_0024_a000,
            width: 32,
            height: 32,
            clear: 0xff40_0000,
            eot_word: 0x0400_1100,
        }
    }
}

/// Everything the draws produce.
#[derive(Clone, Debug, Default)]
pub struct DrawsOut {
    pub stream: Vec<u32>,
    /// (address, words); the PDS data area is one object at `pds_data`.
    pub objects: Vec<(u64, Vec<u32>)>,
    /// PDS data offsets (from the PDS heap) for 3D +0x54 / +0x1d0 / +0x1e8.
    pub render_off: u32,
    pub bg_off: u32,
    pub eot_off: u32,
    pub term: u64,
    /// State record (0x8000020d80) words 0 and 2.
    pub state_record: [u32; 2],
}

pub const GEN: u64 = 0x80_0000_0000;
pub const PDS: u64 = 0xda_0000_0000;
pub const USC: u64 = 0xe0_0000_0000;
pub const LITERALS: [u32; 4] = [0x5555_5556, 0x3f00_0000, 0x3f80_0000, 6];
pub const HEADER_FULL: u32 = 0x00ff_0d87;
pub const HEADER_PDS: u32 = 0x80;
pub const HEADER_PDS_VIEWPORT: u32 = 0x880;
const VS_PRELOAD: usize = 4;

/// PPP state header item widths in words (bit -> words).
fn width(bit: u32) -> Option<usize> {
    match bit {
        0 | 1 | 2 | 7 | 8 | 16..=22 => Some(1),
        10 | 23 => Some(2),
        11 => Some(6),
        _ => None,
    }
}

/// Bytes of a PPP state block = 4 x (1 + item widths).
pub fn state_bytes(header: u32) -> u32 {
    4 * (1 + (0..32).filter(|b| header >> b & 1 != 0).map(|b| width(b).expect("header bit not known")).sum::<usize>()) as u32
}

fn pad16(n: u64) -> u64 {
    n.div_ceil(16) * 16
}
fn r4(n: usize) -> usize {
    n.div_ceil(4) * 4
}
fn f32w(x: f32) -> u32 {
    x.to_bits()
}
fn lo(a: u64) -> u32 {
    a as u32
}
fn hi(a: u64) -> u32 {
    (a >> 32) as u32
}
/// DOUTD control word: last 31, common store 28, ao 13-25, size 0-11.
fn ctrl(ao: u32, n: u32, last: bool) -> u32 {
    (last as u32) << 31 | 1 << 28 | ao << 13 | n
}
/// x0 | x1 << 16, y0 | y1 << 16 (exclusive).
pub fn rect_words(r: Rect) -> [u32; 2] {
    [r.x | (r.x + r.w) << 16, r.y | (r.y + r.h) << 16]
}
/// PPP viewport item {x + w/2, w/2, y + h/2, h/2, 0, 1.0}.
pub fn viewport_item(r: Rect) -> [u32; 6] {
    let (x, y, w, h) = (r.x as f32, r.y as f32, r.w as f32, r.h as f32);
    [f32w(x + w / 2.0), f32w(w / 2.0), f32w(y + h / 2.0), f32w(h / 2.0), 0, f32w(1.0)]
}

/// The layout of `draws` (rules 1-10 of DRAWS-NOTES 2).
pub fn layout(draws: &[DrawIn], p: &Programs) -> DrawsOut {
    let mut o = DrawsOut::default();
    let mut area: Vec<u32> = Vec::new();
    let full = Rect { x: 0, y: 0, w: p.width, h: p.height };
    let add = |ws: &[u32], n: usize, area: &mut Vec<u32>| -> u32 {
        let off = (p.pds_data - PDS) as u32 + 4 * area.len() as u32;
        area.extend_from_slice(ws);
        area.resize(area.len() + n - ws.len(), 0);
        off
    };
    let vs = [0x8000_0001, 0, ((p.usc_vs - USC) >> 2) as u32, 2];
    let vs_off = add(&vs, r4(vs.len() + VS_PRELOAD), &mut area);
    let mut base = p.consts;
    let mut s = Vec::new();
    let mut term = 0;
    for (k, d) in draws.iter().enumerate() {
        let (push, lit) = (base, base + 0x100);
        o.objects.push((push, d.push.to_vec()));
        o.objects.push((push + 0x20, d.colour.to_vec()));
        o.objects.push((lit, LITERALS.to_vec()));
        let fa = push + 0x20;
        let fs = [lo(fa), hi(fa), ctrl(1, 4, true), 0, ((p.usc_frag - USC) >> 2) as u32, 2];
        let fs_off = add(&fs, r4(fs.len()), &mut area);
        let sh = [lo(push), hi(push), ctrl(1, 7, false), ctrl(0xa, 4, true), lo(lit), hi(lit), ((p.usc_sh - USC) >> 2) as u32, 0, 0];
        let sh_off = add(&sh, r4(sh.len()), &mut area);
        let st = base + 0x110;
        let header = if k == 0 { HEADER_FULL } else if d.viewport.is_some() { HEADER_PDS_VIEWPORT } else { HEADER_PDS };
        if k > 0 {
            let mut w = vec![header, fs_off];
            if let Some(v) = d.viewport {
                w.extend_from_slice(&viewport_item(v));
            }
            o.objects.push((st, w));
        } else if let Some(v) = d.viewport {
            o.objects.push((st + 0x20, viewport_item(v).to_vec())); // draw 0: item inside the full state
        }
        let sb = state_bytes(header);
        let rec = st + pad16(sb as u64);
        let (tail, nrec) = match d.index {
            Some(ix) => {
                let size = ix.bits / 8;
                o.objects.push((rec, vec![lo(ix.va), hi(ix.va), (d.first + d.count) * size, (ix.bits == 32) as u32]));
                o.objects.push((rec + 0x10, vec![d.count, 1, d.first, d.vertex_offset as u32]));
                (rec + 0x30, 2)
            }
            None => {
                o.objects.push((rec, vec![d.count, 1, d.first, d.vertex_offset as u32]));
                (rec + 0x10, 1)
            }
        };
        o.objects.push((tail, if d.index.is_some() { vec![0, 0, 4, 0x2000_0000] } else { vec![0, 0x1000_0000, 0, 0] }));
        let stw = 0x0100_0020 | sb << 12;
        let shw = [0x0800_0000, 0x0480_0000, p.sh_code, 0x10000 | (r4(sh.len()) as u32 / 4) << 1, sh_off, 0];
        s.extend_from_slice(&shw);
        let stp = ((st - GEN) >> 2) as u32;
        if k == 0 {
            let sc = rect_words(d.scissor.unwrap_or(full));
            let vp = rect_words(d.viewport.unwrap_or(full));
            s.extend_from_slice(&[0, 0x0900_0000, sc[0], sc[1], 1, 0x0900_0000, vp[0], vp[1], 1, 0x0800_0000, 3, 0x0a00_0000, stp, stw]);
        } else if d.scissor.is_some() || d.viewport.is_some() {
            let rects: Vec<Rect> = d.scissor.into_iter().chain(d.viewport).collect();
            s.push(d.scissor.is_none() as u32);
            for (j, r) in rects.iter().enumerate() {
                let w = rect_words(*r);
                s.extend_from_slice(&[0x0900_0000, w[0], w[1], if j + 1 == rects.len() { 2 } else { 1 }]);
            }
            s.extend_from_slice(&[0x0a00_0000, stp, stw]);
        } else {
            s.extend_from_slice(&[stp, stw]);
        }
        let vsz = (r4(vs.len() + VS_PRELOAD) as u32 / 4) << 1;
        s.extend_from_slice(&[0x0820_0000, 0x0402_7e00, p.vs_code, 0x40_0000 | vsz, vs_off, 0, 0x0020_0080]);
        s.extend_from_slice(&[0x0600_0000, ((tail - GEN) >> 3) as u32, nrec << 23 | 0x10, ((rec - GEN) >> 2) as u32, 0x00fc_0020]);
        term = tail + 0x10;
        base = term;
    }
    let w5 = 4 * s.len() as u32 / 8 + 1; // byte offset of the term word / 8 + 1
    s.extend_from_slice(&[((term - GEN) >> 2) as u32, 0x0100_c020, 0, 0]);
    o.render_off = add(&[((p.usc_eor - USC) >> 2) as u32, 0, 0], 4, &mut area);
    o.bg_off = add(&[lo(term + 0x30), hi(term + 0x30), ctrl(0, 1, true)], 4, &mut area);
    o.eot_off = add(&[lo(term + 0x40), hi(term + 0x40), ctrl(0, 1, true)], 4, &mut area);
    o.objects.push((term, vec![0x0200_0000, 0, 0, 0, 0x400, w5, 0, 0, 0, 0, 1, 0, p.clear, 0, 0, 0, p.eot_word]));
    o.objects.push((p.pds_data, area));
    o.state_record = [((term + 0x10 - GEN) >> 3) as u32, lo(term + 0x20)];
    o.term = term;
    o.stream = s;
    o
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn state_bytes_fit() {
        assert_eq!(state_bytes(HEADER_FULL), 0x5c);
        assert_eq!(state_bytes(HEADER_PDS), 8);
        assert_eq!(state_bytes(HEADER_PDS_VIEWPORT), 0x20);
        assert_eq!(state_bytes(0x183), 0x14);
    }
    #[test]
    fn one_draw_term_word5() {
        let d = DrawIn { push: [0; 7], colour: [0; 4], count: 3, first: 0, index: None, scissor: None, viewport: None, vertex_offset: 0 };
        let o = layout(&[d], &Programs::vendor32());
        assert_eq!(o.stream.len(), 36);
        assert_eq!(o.term, 0x80_0037_5190);
        assert_eq!(o.objects.iter().find(|x| x.0 == o.term).unwrap().1[5], 0x11);
        assert_eq!((o.render_off, o.bg_off, o.eot_off), (0x1f070, 0x1f080, 0x1f090));
    }
}
