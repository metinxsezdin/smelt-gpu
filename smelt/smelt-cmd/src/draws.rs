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
    /// Draw 0's full state: (address, fragment PDS data offset). Its words come from build.rs `consts` (the
    /// constants block's +0x110 state), moved here when literals push it later (layout_prog).
    pub state0: (u64, u32),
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

/// One pipeline (DRAWS-NOTES 8): its program operands. The vendor puts pipeline p (first-use order) at the next
/// program pair and 0xed entry 0xd1 + p; our driver chooses its own, so these are inputs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pipe {
    pub sh_code: u32,
    pub vs_code: u32,
    pub usc_vs: u64,
    pub usc_sh: u64,
    pub usc_frag: u64,
    /// 0xed descriptor index (state item bit 8).
    pub ed: u32,
    /// Colour blending on: ISPA bit 25 and fragment DOUTD ao 2.
    pub blend: bool,
    /// Vertex input from buffers (no corners in push constants): vertex PDS block = fetch words, shared block = literals only.
    pub fetch: bool,
    /// The program's literal block (a property of the compiled vertex/shared program).
    pub literals: [u32; 4],
}

impl Pipe {
    pub fn of(p: &Programs) -> Pipe {
        Pipe { sh_code: p.sh_code, vs_code: p.vs_code, usc_vs: p.usc_vs, usc_sh: p.usc_sh, usc_frag: p.usc_frag, ed: 0xd1, blend: false, fetch: false, literals: LITERALS }
    }
}

/// One vertex binding of a draw: stride, address (buffer + bind offset), bytes from there to the end of the buffer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Binding {
    pub stride: u32,
    pub va: u64,
    pub size: u32,
}

/// Per-draw additions to [`DrawIn`] (pipeline, vertex bindings, push constants written or not).
#[derive(Clone, Debug, PartialEq)]
pub struct DrawExt {
    /// Index into the `pipes` of [`layout_ext`].
    pub pipe: usize,
    /// 1 or 2 bindings for a `fetch` pipe (two: float2 at binding 0, float at binding 1, as captri17's vb2.vert).
    pub bindings: Vec<Binding>,
    /// false: no push constants since the last draw (no push block; colour address stays the last one).
    pub new_push: bool,
}

pub const ISPCTL: u32 = 0x2001_0000;
pub const ISPA: u32 = 0x002e_0f00;
pub const HEADER_PIPE: u32 = 0x181;
pub const HEADER_PIPE_BLEND: u32 = 0x183;
pub const LITERALS_FETCH: [u32; 4] = [0x3f00_0000, 0x3f80_0000, 0, 0];

/// Vertex fetch words of a draw (DRAWS-NOTES 8, rule F): strides, then per binding {va, size, control pair}.
pub fn fetch_words(b: &[Binding]) -> Vec<u32> {
    match b {
        [b0] => vec![b0.stride, 0, lo(b0.va), hi(b0.va), b0.size, 0, 0x8000_0002, 7],
        [b0, b1] => vec![b0.stride, b1.stride, lo(b0.va), hi(b0.va), b0.size, 0, 2, 7, lo(b1.va), hi(b1.va), b1.size, 0, 0x8000_4001, 0xd],
        _ => panic!("1 or 2 bindings"),
    }
}

/// The layout of `draws` (rules 1-10 of DRAWS-NOTES 2), one pipeline.
pub fn layout(draws: &[DrawIn], p: &Programs) -> DrawsOut {
    let ext: Vec<DrawExt> = draws.iter().map(|_| DrawExt { pipe: 0, bindings: vec![], new_push: true }).collect();
    layout_ext(draws, &ext, &[Pipe::of(p)], p)
}

/// Append a stream block; a block never crosses a 2 KiB boundary of the stream (zero words fill up to it; rule 15,
/// corrected by cap24 c04: the vertex block is 6 words and 0x00200080 starts the draw block).
fn block(s: &mut Vec<u32>, pads: &mut Vec<usize>, w: &[u32]) {
    block_in(s, pads, w, 512)
}

/// The state part of a draw pads only at 4 KiB (cap24 c03: it may cross 2 KiB).
fn block_in(s: &mut Vec<u32>, pads: &mut Vec<usize>, w: &[u32], unit: usize) {
    let room = unit - s.len() % unit;
    if w.len() > room {
        pads.push(s.len());
        s.resize(s.len() + room, 0);
    }
    s.extend_from_slice(w);
}

/// Several pipelines, vertex buffers and many draws (DRAWS-NOTES 8, rules 11-15). Draw 0 may blend (ISPA bit 25
/// over the caller's full state, capst), and a pipeline change cannot come with a viewport change (not seen).
pub fn layout_ext(draws: &[DrawIn], ext: &[DrawExt], pipes: &[Pipe], p: &Programs) -> DrawsOut {
    layout_frag(draws, ext, pipes, p, &[])
}

/// One DOUTD of a fragment PDS data block: `words` 32-bit words from `src` to shared register / ao `dst`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FragDma {
    pub src: u64,
    pub dst: u32,
    pub words: u32,
}

/// Term word 1: the last 32-pixel block index per axis, (ceil(w/32)-1) << 18 | (ceil(h/32)-1).
/// [meas 150/150 sized captures, 56 sizes 32x32..2400x1080 (capsz, capsz2, cap12, cap16, obw, present p2 0x00600036)]
/// Not measured with a scissor on a target above 32x32 (a05_sc / a06_scsw are 32x32): layout_prog_opt refuses it.
pub fn term_extent(w: u32, h: u32) -> u32 {
    (w.div_ceil(32) - 1) << 18 | (h.div_ceil(32) - 1)
}

/// Uniform-buffer records (TARGET4-NOTES 11): one {address lo, address hi, size in bytes, 0} per buffer in binding
/// order. The caller writes them (e.g. at 0x8000020c00) and DMAs 4n-1 words of them to S0 as the first [`FragDma`].
pub fn ubo_records(bufs: &[(u64, u32)]) -> Vec<u32> {
    bufs.iter().flat_map(|&(va, size)| [lo(va), hi(va), size, 0]).collect()
}

/// A texture/sampler descriptor DMA (SAMPLE-NOTES 5): 2 words from the descriptor page + offset to shared 0.
pub fn sample_desc_dma(desc: u64) -> FragDma {
    FragDma { src: desc, dst: 0, words: 2 }
}

/// Fragment PDS data block: DOUTD operands in first-fit slots (64-bit pairs on even words), then DOUTU {usc, hi} and
/// its control 0 (vtx.py `dma_program`). One colour DMA -> 0x20 bytes, two DMAs -> 0x30, none -> 0x10.
/// `usc` None: no DOUTU (a fragment side folded to constants, no USC program; cap19 B_premul: one DMA, 0x10 bytes).
pub fn frag_block(dmas: &[FragDma], usc: Option<(u64, u32)>) -> Vec<u32> {
    let mut w: Vec<Option<u32>> = Vec::new();
    let mut put = |vals: &[u32]| {
        let n = vals.len();
        let mut i = 0;
        while (0..n).any(|k| w.get(i + k).is_some_and(|x| x.is_some())) || (n == 2 && i % 2 == 1) {
            i += 1;
        }
        if w.len() < i + n {
            w.resize(i + n, None);
        }
        for (k, v) in vals.iter().enumerate() {
            w[i + k] = Some(*v);
        }
    };
    for (i, d) in dmas.iter().enumerate() {
        put(&[lo(d.src), hi(d.src)]);
        put(&[ctrl(d.dst, d.words, i + 1 == dmas.len())]);
    }
    if let Some((usc, usc_hi)) = usc {
        put(&[((usc - USC) >> 2) as u32, usc_hi]);
        put(&[0]);
    }
    w.into_iter().map(|x| x.unwrap_or(0)).collect()
}

/// A draw's fragment PDS data: the DMA list (push colour, literals, uniform records, sampler descriptors, in the
/// program's order) and whether the block ends with the DOUTU of the pipeline's fragment USC program.
#[derive(Clone, Debug, PartialEq)]
pub struct FragData {
    pub dmas: Vec<FragDma>,
    pub doutu: bool,
}

/// [`layout_ext`] with the fragment PDS data given per draw (`frag[k]`; missing or None = the push colour DMA, 4 words
/// to ao 1, ao 2 when blending, with DOUTU).
pub fn layout_frag(draws: &[DrawIn], ext: &[DrawExt], pipes: &[Pipe], p: &Programs, frag: &[Option<FragData>]) -> DrawsOut {
    let progs: Vec<Option<DrawProg>> = frag.iter().map(|f| f.as_ref().map(|f| DrawProg {
        lits: vec![],
        frag: f.dmas.iter().map(|d| Dma { src: Src::Va(d.src), dst: d.dst, words: d.words }).collect(),
        frag_doutu: f.doutu,
        shared: None,
        vs_outputs: 4,
    })).collect();
    layout_prog(draws, ext, pipes, p, &progs)
}

/// Source of a PDS DMA in a [`DrawProg`]: an offset in the draw's push block, one of its literal blocks, or an address.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Src {
    Push(u32),
    Lit(usize),
    Va(u64),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Dma {
    pub src: Src,
    pub dst: u32,
    pub words: u32,
}

/// The constants and PDS data a compiled program pair needs for one draw (lod13 / 020335d65f shape, SAMPLE-NOTES 6):
/// literal blocks placed after the push block (each padded to 16 bytes, cap lod13 n4: +0x100 fragment literals,
/// +0x130 shared literals, state after them), the fragment DMA list (+ DOUTU or not), the shared DMA list (None = the
/// push 7 words to ao 1 + the pipeline literals 4 words to ao 0xa), and the vertex output count (VDM vertex header:
/// 4 0x08200000, 5 0x08280078, 6 0x0830006c, 8 0x0840005c, 12 0x08600048 [meas, mkvary.py]).
#[derive(Clone, Debug, PartialEq)]
pub struct DrawProg {
    pub lits: Vec<Vec<u32>>,
    pub frag: Vec<Dma>,
    pub frag_doutu: bool,
    pub shared: Option<Vec<Dma>>,
    pub vs_outputs: u32,
}

/// Erase blend (Zero, 1-SA) on BGRA8 (`mtlstate::AttBlend::ProgrammedAlphaOnly`): the compiled program reads the
/// colour's alpha only, one word from push + 0x2c (colour + 0xc) to ao 1, then DOUTU; literals and shared block as
/// the default draw [meas capst f_bgra8_b7, capmix2 b_erase_40/80/c0: `0037502c 00000080 90002001 0 000925a0 0`].
pub fn erase_prog() -> DrawProg {
    DrawProg { lits: vec![], frag: vec![Dma { src: Src::Push(0x2c), dst: 1, words: 1 }], frag_doutu: true, shared: None, vs_outputs: 4 }
}

/// A textured fragment job from its parameters alone: N literal words, M uniform words read from a buffer at
/// byte offsets, one texture + sampler descriptor (7 words: image state + sampler), our USC program, and the
/// pipeline's shared-program literals. Shared-register placement: the descriptor register comes from the USC
/// program (`desc_ao`: the vendor compiler put it at 2, 4, 6 for N 3, 6, 9 but 24 for N 27, so it is no function of
/// N), then uniforms at desc_ao + 7 and literals at uniforms + M + 2 [fit tap1/tap2 (N 3, M 3); held out, all words
/// right: tap3 (N 9), blurC/blurD (N 6), blurBL (N 27, M 7 from offset 8)]; DMA order uniforms, literals, descriptor; shared block push 7 words to ao 1 + its literals 6 to ao 0xa.
#[derive(Clone, Debug, PartialEq)]
pub struct FragJob {
    pub lits: Vec<u32>,
    /// (buffer address, byte offset of each uniform word)
    pub ubo: (u64, Vec<u32>),
    /// Descriptor address (image + sampler, 7 words), e.g. 0x8000020c00.
    pub desc: u64,
    /// First shared register of the descriptor, as the USC program reads it.
    pub desc_ao: u32,
    /// The pipeline's shared-program literal words (captures: 6 words, 0x55555556 ...).
    pub shared_lits: Vec<u32>,
    /// A per-draw USC program started by the fragment block's DOUTU (tap/blur forms); false: the per-pixel program
    /// runs from the 0xed entry and the block has no DOUTU (fin_rgb / fin_a, N = 0) [meas].
    pub doutu: bool,
    pub vs_outputs: u32,
}

/// Largest counts proven by a capture with this layout: literals 27 (blurBL), uniform words 7 (blurBL).
pub const FRAG_JOB_MAX_LITS: usize = 27;
pub const FRAG_JOB_MAX_UBO: usize = 7;

/// [`FragJob`] -> the [`DrawProg`] for [`layout_prog_opt`]. Refuses by name what no capture proves: literal counts
/// that are not a multiple of 3 up to 27, uniform words that are not 1..=7 contiguous words (offsets 0 and 8 seen).
pub fn frag_job(j: &FragJob) -> Result<DrawProg, String> {
    let n = j.lits.len();
    if n % 3 != 0 || n > FRAG_JOB_MAX_LITS || (n == 0) == j.doutu {
        return Err(format!("refused: {n} literal words (proven: multiples of 3 up to {FRAG_JOB_MAX_LITS} with a DOUTU, 0 without (fin); chaind13's 26-word form has another layout)"));
    }
    let (va, offs) = &j.ubo;
    if offs.is_empty() || offs.len() > FRAG_JOB_MAX_UBO || offs[0] % 4 != 0 || offs.iter().enumerate().any(|(i, &o)| o != offs[0] + 4 * i as u32) {
        return Err(format!("refused: uniform words at {offs:?} (proven: 1..={FRAG_JOB_MAX_UBO} contiguous words; split ones need a DMA each, unmeasured)"));
    }
    if n == 0 && (j.desc_ao != 0 || offs.len() != 2) {
        return Err(format!("refused: fin form (no literals, no DOUTU) with descriptor at sh {} and {} uniform words: the program reads bias at sh 7 and h at sh 8 (A = 8) only as fin placed them (descriptor sh 0, 2 words at sh 7)", j.desc_ao, offs.len()));
    }
    let m = offs.len() as u32;
    let d = j.desc_ao;
    let u = d + 7;
    let l = u + m + 2;
    let mut frag = vec![Dma { src: Src::Va(va + offs[0] as u64), dst: u, words: m }];
    let mut lits = vec![];
    if n > 0 {
        frag.push(Dma { src: Src::Lit(0), dst: l, words: n as u32 });
        lits.push(j.lits.clone());
    }
    frag.push(Dma { src: Src::Va(j.desc), dst: d, words: 7 });
    let sl = lits.len();
    lits.push(j.shared_lits.clone());
    Ok(DrawProg {
        lits,
        frag,
        frag_doutu: j.doutu,
        shared: Some(vec![Dma { src: Src::Push(0), dst: 1, words: 7 }, Dma { src: Src::Lit(sl), dst: 0xa, words: j.shared_lits.len() as u32 }]),
        vs_outputs: j.vs_outputs,
    })
}

/// One word of a per-draw constant block (a48954cef083cbd35's ConstBlock): a 32-bit float, or a half widened to a
/// float, read from the buffer bound at fragment `binding`, `byte` bytes in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConstSrc {
    F32 { binding: u32, byte: u32 },
    HalfToF32 { binding: u32, byte: u32 },
    /// Worked out of one buffer's constants: [`Made::of`].
    Made { binding: u32, made: Made },
    /// A constant of the shader (f32 bits), no buffer read.
    Bits(u32),
    /// `set[0]` if a bit of `mask` is set in the 8-, 16- or 32-bit integer there, else `set[1]`.
    Flag { binding: u32, byte: u32, bits: u8, mask: u32, set: [u32; 2] },
    /// An address: no word that a buffer holds, so it is refused here; whoever builds the job must write it.
    Address { binding: u32 },
}

/// The compiler's description of the block: one entry per 32-bit word, in order.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct ConstBlock {
    pub words: Vec<ConstSrc>,
}

/// A buffer bound at a fragment index for one draw, as the commit sees it.
pub struct BoundBuf<'a> {
    pub bytes: &'a [u8],
    /// The GPU may write this buffer (compute / blit destination, render target, or a shader store through a writable
    /// argument): its contents at commit are not what the GPU would read.
    pub gpu_writable: bool,
}

/// Calculations with constants of a draw, by the bytes of their operands in one buffer. Each step is rounded to f32 as iOS's live programs do it (SOLVER-NOTES, 2026-12-24: luma_boost, the four rims), a reciprocal once and
/// exactly: whether the GPU's own is the nearest f32 is not known, so there the last bit may be another.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Made {
    /// The product of two halves, rounded to a half (ties to even).
    Product([u32; 2]),
    /// 1 / a of a half.
    Over(u32),
    /// 1 / max(1 - a, .0001) of a half.
    OverRest(u32),
    /// 1 + a of a half.
    OneMore(u32),
    /// iOS's rounded corner, of three floats there: its kind where x and where y is the larger, and its radius. How far it reaches: 1.5287 radii.
    CornerReach(u32),
    /// 1 over that.
    OverCornerReach(u32),
    /// How far the box is drawn in: between that and the radius, by the larger of the two kinds.
    CornerInset(u32),
}

impl Made {
    /// The value; None if it is not finite, or if a product to a half is not 0 and less than the least ordinary half: what the GPU makes of those is not known.
    pub fn of<E>(&self, half: &dyn Fn(u32) -> Result<f32, E>, float: &dyn Fn(u32) -> Result<f32, E>) -> Result<Option<f32>, E> {
        const TINY: f32 = f32::from_bits(0x38d1_c000); // the half .00010001659, as the programs have it
        let reach = |at: u32| -> Result<f32, E> { Ok(float(at + 8)?.abs() * f32::from_bits(0x3fc3_ab4b)) };
        let x = match *self {
            Made::Product([a, b]) => return Ok(half_product(half(a)?.to_bits(), half(b)?.to_bits()).map(f32::from_bits)),
            Made::Over(a) => 1.0 / half(a)?,
            Made::OverRest(a) => {
                let rest = 1.0 - half(a)?;
                // max would hide a NaN
                if rest.is_nan() { return Ok(None) }
                1.0 / rest.max(TINY)
            }
            Made::OneMore(a) => half(a)? + 1.0,
            Made::CornerReach(at) => reach(at)?,
            Made::OverCornerReach(at) => 1.0 / reach(at)?,
            Made::CornerInset(at) => {
                let (x, y, radius) = (float(at)?, float(at + 4)?, float(at + 8)?.abs());
                if x.is_nan() || y.is_nan() { return Ok(None) }
                let kind = x.max(y);
                kind.mul_add(radius, (1.0 - kind) * reach(at)?)
            }
        };
        Ok(x.is_finite().then_some(x))
    }
}

/// Two halves, as f32 bits: their product rounded once to a half, ties to even, as f32 bits. None for one that is not finite, or not 0 and less than the least ordinary half: what the GPU makes of
/// those is not known.
pub fn half_product(a: u32, b: u32) -> Option<u32> {
    // 11 bits by 11 bits: exact in f32
    let x = f32::from_bits(a) * f32::from_bits(b);
    if x == 0.0 { return Some(x.to_bits()) }
    let w = x.to_bits();
    let (rest, low) = (w & 0x1fff, w & !0x1fff);
    let r = f32::from_bits(low + if rest > 0x1000 || rest == 0x1000 && low & 0x2000 != 0 { 0x2000 } else { 0 });
    (r.is_finite() && x.abs() >= f32::from_bits(0x3880_0000) && r.abs() <= 65504.0).then_some(r.to_bits())
}

/// IEEE half -> float, exact (every half is a float): zeros, subnormals (renormalised), infinities, NaNs (payload
/// kept in the top mantissa bits).
pub fn half_to_f32(h: u16) -> u32 {
    let s = (h as u32 & 0x8000) << 16;
    let e = (h >> 10) as u32 & 0x1f;
    let m = h as u32 & 0x3ff;
    match (e, m) {
        (0, 0) => s,
        (0, _) => {
            // subnormal: m * 2^-24; shift the leading 1 to bit 10
            let k = m.leading_zeros() - 21; // bits to shift so bit 10 is set
            let m2 = (m << k) & 0x3ff;
            s | (127 - 15 + 1 - k) << 23 | m2 << 13
        }
        (0x1f, _) => s | 0x7f80_0000 | m << 13,
        _ => s | (e + 127 - 15) << 23 | m << 13,
    }
}

/// Resolves the block at COMMIT time (never at encode) from the draw's bound fragment buffers: one fresh word list
/// per draw, which the caller writes into a block the GPU is not reading (a per-draw allocation, not reused before
/// that draw's fence) and points the uniform DMA at (FragJob.ubo = (block address, 0, 4, ..)). Refused by name: an
/// unbound binding, a buffer the GPU may write, a misaligned offset (F32 4 bytes, half 2 bytes), an offset out of
/// range, more words than one uniform DMA proven (FRAG_JOB_MAX_UBO).
pub fn commit_const_block<'a>(b: &ConstBlock, bound: &dyn Fn(u32) -> Option<BoundBuf<'a>>) -> Result<Vec<u32>, String> {
    if b.words.is_empty() || b.words.len() > FRAG_JOB_MAX_UBO {
        return Err(format!("refused: constant block of {} words (proven 1..={FRAG_JOB_MAX_UBO})", b.words.len()));
    }
    let mut out = Vec::with_capacity(b.words.len());
    for (i, w) in b.words.iter().enumerate() {
        let (binding, byte, size) = match *w {
            ConstSrc::F32 { binding, byte } => (binding, byte, 4usize),
            ConstSrc::HalfToF32 { binding, byte } => (binding, byte, 2usize),
            ConstSrc::Made { binding, made } => {
                // each operand by the rules of a single one
                let one = |src| commit_const_block(&ConstBlock { words: vec![src] }, bound).map(|w| f32::from_bits(w[0]));
                let x = made.of(&|byte| one(ConstSrc::HalfToF32 { binding, byte }), &|byte| one(ConstSrc::F32 { binding, byte }))?;
                out.push(x.ok_or_else(|| format!("refused: word {i}: {made:?} is no ordinary number"))?.to_bits());
                continue;
            }
            ConstSrc::Bits(x) => {
                out.push(x);
                continue;
            }
            ConstSrc::Address { binding } => return Err(format!("refused: word {i}: the address of fragment buffer {binding} is not known here")),
            ConstSrc::Flag { binding, byte, bits, .. } if [8, 16, 32].contains(&bits) => (binding, byte, bits as usize / 8),
            ConstSrc::Flag { bits, .. } => return Err(format!("refused: word {i}: a flag of {bits} bits")),
        };
        let buf = bound(binding).ok_or(format!("refused: word {i}: nothing bound at fragment buffer {binding}"))?;
        if buf.gpu_writable {
            return Err(format!("refused: word {i}: fragment buffer {binding} can be written by the GPU (a copy at commit is not what the GPU reads)"));
        }
        let at = byte as usize;
        if at % size != 0 {
            return Err(format!("refused: word {i}: offset {byte} in fragment buffer {binding} not {size}-byte aligned"));
        }
        let x = buf.bytes.get(at..at + size).ok_or(format!("refused: word {i}: bytes {byte}..{} outside fragment buffer {binding} ({} bytes)", at + size, buf.bytes.len()))?;
        if let ConstSrc::Flag { mask, set, .. } = *w {
            let v = x.iter().rev().fold(0u32, |a, &b| a << 8 | b as u32);
            out.push(set[(v & mask == 0) as usize]);
            continue;
        }
        out.push(match size {
            4 => u32::from_le_bytes([x[0], x[1], x[2], x[3]]),
            _ => half_to_f32(u16::from_le_bytes([x[0], x[1]])),
        });
    }
    Ok(out)
}

/// VDM vertex block header by vertex output count [meas table, mkvary.py]; None for counts not seen.
pub fn vertex_header(outputs: u32) -> Option<u32> {
    match outputs {
        4 => Some(0x0820_0000),
        5 => Some(0x0828_0078),
        6 => Some(0x0830_006c),
        7 => Some(0x0838_0064), // [meas cap23 b_v, l_v, B_*]
        8 => Some(0x0840_005c),
        9 => Some(0x0848_0054), // [meas c23vs s_full, s_fullpush]
        10 => Some(0x0850_0050), // [meas v10_all, aee9542a0f753fc1b, matched its prediction]
        12 => Some(0x0860_0048),
        _ => None,
    }
}

/// [`layout_ext`] with a [`DrawProg`] per draw (None = the old push-colour form).
pub fn layout_prog(draws: &[DrawIn], ext: &[DrawExt], pipes: &[Pipe], p: &Programs, progs: &[Option<DrawProg>]) -> DrawsOut {
    layout_prog_opt(draws, ext, pipes, p, progs, &[])
}

/// Per-draw options of [`layout_prog_opt`] for draws built fully from our own parts (HM1: varying, two attributes,
/// a uniform-buffer matrix) [fit HM1]. Default = `layout_prog` exactly.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DrawOpts {
    /// Vertex PDS data from the caller (pds.rs: fetch DMAs + DOUTU): (words, block size in words, attribute
    /// the high field of the VDM size word `nb << 22 | (size / 4) << 1`: from the compiled program (vertex.rs
    /// VertexProgram.vdm_w23_inputs; ceil(R / 2) of the R registers it uses, fetched ones in 410 of 424 captures,
    /// aee9542a0f753fc1b's rule over ~800 va captures) [HM1: 20 words, R 6 -> nb 3 -> 0x00c0000a].
    pub vs_data: Option<(Vec<u32>, usize, u32)>,
    /// No literal block: the state follows the push block directly (consts + 0x100) [HM1].
    pub no_literals: bool,
    /// No per-draw fragment PDS data block: state word 4 = 0 (a plain varying draw) [HM1].
    pub no_frag_block: bool,
    /// The shared block has no DOUTU (no shared program) [HM1].
    pub shared_no_doutu: bool,
    /// Second word of the fragment block's DOUTU, from the compiled program (None = 2, the layout_prog form).
    /// [meas: 2 in cap19 and most captures; 0 in blurBL (per-draw program), c23vs p_pair/p_pairo, cap24 k2/k4;
    /// rule open]
    pub frag_doutu_hi: Option<u32>,
}

/// [`layout_prog`] with [`DrawOpts`] per draw (missing entries = default).
pub fn layout_prog_opt(draws: &[DrawIn], ext: &[DrawExt], pipes: &[Pipe], p: &Programs, progs: &[Option<DrawProg>],
    opts: &[DrawOpts]) -> DrawsOut {
    assert_eq!(draws.len(), ext.len());
    assert!(!(draws.iter().any(|d| d.scissor.is_some()) && (p.width > 32 || p.height > 32)),
        "refused: scissor on a target above 32x32 (term_extent unmeasured there; a05_sc/a06_scsw are 32x32)");
    let dflt = DrawOpts::default();
    let mut o = DrawsOut::default();
    let mut area: Vec<u32> = Vec::new();
    let full = Rect { x: 0, y: 0, w: p.width, h: p.height };
    let add = |ws: &[u32], n: usize, area: &mut Vec<u32>| -> u32 {
        let mut off = (p.pds_data - PDS) as u32 + 4 * area.len() as u32;
        if (off & 0x7ff) + 4 * n as u32 > 0x800 {
            // a PDS data block never crosses a 2 KiB boundary (rule 16)
            area.resize(area.len() + ((0x800 - (off & 0x7ff)) / 4) as usize, 0);
            off = (p.pds_data - PDS) as u32 + 4 * area.len() as u32;
        }
        area.extend_from_slice(ws);
        area.resize(area.len() + n - ws.len(), 0);
        off
    };
    let mut base = p.consts;
    let mut s = Vec::new();
    let mut term = 0;
    let mut vs_off = 0;
    let mut vsz = 0;
    let mut colour = 0;
    let mut push = 0;
    let mut pads = Vec::new();
    for (k, (d, e)) in draws.iter().zip(ext).enumerate() {
        let pi = pipes[e.pipe];
        let prev = (k > 0).then(|| pipes[ext[k - 1].pipe]);
        let op = opts.get(k).unwrap_or(&dflt);
        if let Some((w, n, nb)) = &op.vs_data {
            vs_off = add(w, *n, &mut area);
            vsz = nb << 22 | (*n as u32 / 4) << 1;
        } else if pi.fetch || prev != Some(pi) {
            let (vs, n) = if pi.fetch {
                let mut w = fetch_words(&e.bindings);
                w.push(((pi.usc_vs - USC) >> 2) as u32);
                (w, 8 * e.bindings.len() + 8) // 0x40 / 0x60 bytes
            } else {
                (vec![0x8000_0001, 0, ((pi.usc_vs - USC) >> 2) as u32, 2], r4(4 + VS_PRELOAD))
            };
            let nb = if pi.fetch { e.bindings.len() as u32 } else { 1 };
            vs_off = add(&vs, n, &mut area);
            vsz = nb << 22 | (n as u32 / 4) << 1;
        }
        // a push block (0x100 bytes) never crosses a 2 KiB boundary: it moves to it (rule 16)
        if k > 0 && e.new_push && (base & 0x7ff) + 0x100 > 0x800 {
            base = (base | 0x7ff) + 1;
        }
        let lit = if e.new_push || k == 0 {
            o.objects.push((base, d.push.to_vec()));
            o.objects.push((base + 0x20, d.colour.to_vec()));
            colour = base + 0x20;
            push = base;
            base + 0x100
        } else {
            base
        };
        let pg = progs.get(k).and_then(|x| x.as_ref());
        let mut lit_va = Vec::new();
        let mut after = lit + 0x10;
        match pg {
            Some(g) if !g.lits.is_empty() => {
                let mut a = lit;
                for l in &g.lits {
                    o.objects.push((a, l.clone()));
                    lit_va.push(a);
                    a += pad16(4 * l.len() as u64);
                }
                after = a;
            }
            _ if op.no_literals => after = lit,
            _ => o.objects.push((lit, pi.literals.to_vec())),
        }
        let resolve = |d: &Dma| FragDma {
            src: match d.src {
                Src::Push(x) => push + x as u64,
                Src::Lit(i) => lit_va[i],
                Src::Va(v) => v,
            },
            dst: d.dst,
            words: d.words,
        };
        let usc = Some((pi.usc_frag, op.frag_doutu_hi.unwrap_or(2 * !pi.blend as u32)));
        let fs = match pg {
            Some(g) => frag_block(&g.frag.iter().map(resolve).collect::<Vec<_>>(), if g.frag_doutu { usc } else { None }),
            _ => frag_block(&[FragDma { src: colour, dst: 1 + pi.blend as u32, words: 4 }], usc),
        };
        let fs_off = if op.no_frag_block { 0 } else { add(&fs, r4(fs.len()), &mut area) };
        let sh: Vec<u32> = if let Some(l) = pg.and_then(|g| g.shared.as_ref()) {
            frag_block(&l.iter().map(resolve).collect::<Vec<_>>(), if op.shared_no_doutu { None } else { Some((pi.usc_sh, 0)) })
        } else if pi.fetch {
            vec![lo(lit), hi(lit), ctrl(2, 2, true), 0]
        } else {
            vec![lo(push), hi(push), ctrl(1, 7, false), ctrl(0xa, 4, true), lo(lit), hi(lit), ((pi.usc_sh - USC) >> 2) as u32, 0, 0]
        };
        let sh_off = add(&sh, r4(sh.len()), &mut area);
        let st = after;
        if k == 0 {
            o.state0 = (st, fs_off);
        }
        let newpipe = prev.is_some_and(|q| q != pi);
        let blendch = prev.is_some_and(|q| q.blend != pi.blend);
        let header = if k == 0 {
            if pi.blend {
                // draw 0 blended: its full state's ISPA (consts + 0x118 = state0 + 8) gets bit 25; the fragment
                // block above already has the blend form [meas capst d_b1/d_b3_first, e_*, f_*, g_*: 10 first-draw
                // captures, ISPA 022e0f00, the rest of the draw state as unblended]
                o.objects.push((st + 8, vec![ISPA | 1 << 25]));
            }
            HEADER_FULL
        } else if blendch {
            HEADER_PIPE_BLEND
        } else if newpipe {
            HEADER_PIPE
        } else if d.viewport.is_some() {
            HEADER_PDS_VIEWPORT
        } else {
            HEADER_PDS
        };
        assert!(!(k > 0 && (newpipe || blendch) && d.viewport.is_some()), "pipeline and viewport change together: not seen");
        if k > 0 {
            let mut w = vec![header];
            match header {
                HEADER_PIPE_BLEND => w.extend([ISPCTL, ISPA | (pi.blend as u32) << 25, fs_off, pi.ed]),
                HEADER_PIPE => w.extend([ISPCTL, fs_off, pi.ed]),
                _ => w.push(fs_off),
            }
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
        let mut w = vec![0x0800_0000, 0x0480_0000, pi.sh_code, 0x10000 | (r4(sh.len()) as u32 / 4) << 1, sh_off, 0];
        let stp = ((st - GEN) >> 2) as u32;
        if k == 0 {
            let sc = rect_words(d.scissor.unwrap_or(full));
            let vp = rect_words(d.viewport.unwrap_or(full));
            w.extend_from_slice(&[0, 0x0900_0000, sc[0], sc[1], 1, 0x0900_0000, vp[0], vp[1], 1, 0x0800_0000, 3, 0x0a00_0000, stp, stw]);
        } else if d.scissor.is_some() || d.viewport.is_some() {
            let rects: Vec<Rect> = d.scissor.into_iter().chain(d.viewport).collect();
            w.push(d.scissor.is_none() as u32);
            for (j, r) in rects.iter().enumerate() {
                let rw = rect_words(*r);
                w.extend_from_slice(&[0x0900_0000, rw[0], rw[1], if j + 1 == rects.len() { 2 } else { 1 }]);
            }
            w.extend_from_slice(&[0x0a00_0000, stp, stw]);
        } else {
            w.extend_from_slice(&[stp, stw]);
        }
        block(&mut s, &mut pads, &w[..6]); // the 6-word header is a block; the rest may cross (cap24 c03/c04)
        s.extend_from_slice(&w[6..]);
        let vh = vertex_header(pg.map_or(4, |g| g.vs_outputs)).expect("vertex output count not measured");
        block(&mut s, &mut pads, &[vh, 0x0402_7e00, pi.vs_code, vsz, vs_off, 0]);
        block(&mut s, &mut pads, &[0x0020_0080, 0x0600_0000, ((tail - GEN) >> 3) as u32, nrec << 23 | 0x10, ((rec - GEN) >> 2) as u32, 0x00fc_0020]);
        term = tail + 0x10;
        base = term;
    }
    block(&mut s, &mut pads, &[((term - GEN) >> 2) as u32, 0x0100_c020, 0, 0]);
    // term: one {0x400 + 0x100 c, length in 8-byte units} pair per 2 KiB chunk c of the stream, up to the term word;
    // a chunk ending in 4 KiB padding stops at the padding (rule 14)
    let tw = 4 * (s.len() - 4);
    let mut pairs = Vec::new();
    for c in 0..=tw / 0x800 {
        let start = c * 0x800;
        let len = if c == tw / 0x800 {
            (tw - start) / 8 + 1
        } else {
            // a chunk that ends in padding stops where the padding starts
            let end = pads.iter().map(|&p| 4 * p).find(|&p| p > start && p < start + 0x800).unwrap_or(start + 0x800);
            (end - start).div_ceil(8)
        };
        pairs.extend([0x400 + 0x100 * c as u32, len as u32]);
    }
    let np = pairs.len() / 2; // count word at 2n + 6, +2 for odd n (fit n = 1, 2, 8; cap24 n = 3, 11)
    let count = (2 * np + 6 + 2 * (np % 2)).max(10);
    let mut tv = vec![0x0200_0000, term_extent(p.width, p.height), 0, 0];
    tv.extend(&pairs);
    tv.resize(count, 0);
    tv.extend([(pairs.len() / 2) as u32, 0, p.clear, 0, 0, 0, p.eot_word]);
    let (bg, eot) = (term + 4 * (count as u64 + 2), term + 4 * (count as u64 + 6));
    o.render_off = add(&[((p.usc_eor - USC) >> 2) as u32, 0, 0], 4, &mut area);
    o.bg_off = add(&[lo(bg), hi(bg), ctrl(0, 1, true)], 4, &mut area);
    o.eot_off = add(&[lo(eot), hi(eot), ctrl(0, 1, true)], 4, &mut area);
    o.objects.push((term, tv));
    o.objects.push((p.pds_data, area));
    o.state_record = [((term + 0x10 - GEN) >> 3) as u32, lo(term + 4 * (count as u64 - 2))];
    o.term = term;
    o.stream = s;
    o
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_product_of_halves_is_the_nearest_half() {
        let one = |h: u16| f32::from_bits(half_to_f32(h));
        let all: Vec<f64> = (0u16..0x7c00).map(|h| one(h) as f64).collect();
        let mut n = 0;
        for a in (0u16..0x7c00).step_by(37) {
            for b in (0x0011u16..0x7c00).step_by(151) {
                let x = one(a) as f64 * one(b) as f64;
                let got = half_product(half_to_f32(a), half_to_f32(b));
                if x == 0.0 { assert_eq!(got, Some(0)); continue }
                if x < 2f64.powi(-14) { assert_eq!(got, None, "{a:#x} {b:#x}"); continue }
                // the two halves around it, by a search over all of them in order
                let up = all.partition_point(|&h| h < x) as u16;
                // beyond the largest half: from the middle to the next power of two on it is no number
                if up >= 0x7c00 { assert_eq!(got, (x < 65520.0).then(|| 65504f32.to_bits()), "{a:#x} {b:#x}"); continue }
                let (d, e) = (up - 1, up);
                let (l, r) = (x - one(d) as f64, one(e) as f64 - x);
                let want = if l < r || l == r && d & 1 == 0 { d } else { e };
                assert_eq!(got, Some(half_to_f32(want)), "{a:#x} {b:#x}");
                assert_eq!(half_product(half_to_f32(a | 0x8000), half_to_f32(b)), Some(half_to_f32(want | 0x8000)));
                n += 1;
            }
        }
        assert!(n > 50_000, "{n}");
        assert_eq!((half_product(half_to_f32(0x7c00), half_to_f32(0x3c00)), half_product(half_to_f32(0x7e00), half_to_f32(0x3c00))), (None, None));
    }

    #[test]
    fn a_product_in_a_block() {
        let b1 = [0x00u8, 0x3c, 0x00, 0x40, 0x9a, 0x39, 0x01, 0x00]; // 1, 2, 0.7001953125, the least half of all
        let bound = |i: u32| (i == 1).then(|| BoundBuf { bytes: &b1, gpu_writable: false });
        let c = |bytes| commit_const_block(&ConstBlock { words: vec![ConstSrc::Made { binding: 1, made: Made::Product(bytes) }] }, &bound);
        assert_eq!((c([4, 0]).unwrap(), c([4, 2]).unwrap()), (vec![0.7001953125f32.to_bits()], vec![1.400390625f32.to_bits()]));
        assert!(c([6, 0]).unwrap_err().contains("no ordinary number") && c([5, 0]).unwrap_err().contains("aligned") && c([0, 8]).unwrap_err().contains("outside"));
    }

    #[test]
    fn what_a_corner_makes_of_its_constants() {
        let mut b = vec![0u8; 24];
        for (i, x) in [0.0f32, 1.0, -10.0].iter().enumerate() { b[4 * i..4 * i + 4].copy_from_slice(&x.to_le_bytes()) }
        b[12..14].copy_from_slice(&0x4800u16.to_le_bytes()); // 8
        b[14..16].copy_from_slice(&0x3800u16.to_le_bytes()); // .5
        b[16..18].copy_from_slice(&0x3c00u16.to_le_bytes()); // 1
        b[20..24].copy_from_slice(&f32::NAN.to_le_bytes());
        let bound = |i: u32| (i == 1).then(|| BoundBuf { bytes: &b, gpu_writable: false });
        let c = |made| commit_const_block(&ConstBlock { words: vec![ConstSrc::Made { binding: 1, made }] }, &bound).map(|w| f32::from_bits(w[0]));
        assert_eq!((c(Made::Over(12)).unwrap(), c(Made::OneMore(12)).unwrap(), c(Made::OverRest(14)).unwrap()), (0.125, 9.0, 2.0));
        // 1 - 1: held to the least the programs divide by
        assert_eq!(c(Made::OverRest(16)).unwrap(), 1.0 / f32::from_bits(0x38d1_c000));
        let reach = 10.0 * f32::from_bits(0x3fc3_ab4b);
        assert_eq!((c(Made::CornerReach(0)).unwrap(), c(Made::OverCornerReach(0)).unwrap()), (reach, 1.0 / reach));
        // of kind 1 the radius itself
        assert_eq!(c(Made::CornerInset(0)).unwrap(), 10.0);
        // the last of the three is no number; a half of 0; three floats of which one lies outside
        assert!(c(Made::CornerReach(12)).unwrap_err().contains("no ordinary number") && c(Made::Over(18)).unwrap_err().contains("no ordinary number") && c(Made::CornerInset(16)).unwrap_err().contains("outside"));
    }

    #[test]
    fn half_conversion() {
        for (h, f) in [(0u16, 0.0f32), (0x8000, -0.0), (0x3c00, 1.0), (0xc000, -2.0), (0x3555, 0.333251953125), (0x7bff, 65504.0),
            (0x0001, 5.960464477539063e-8), (0x03ff, 6.097555160522461e-5), (0x0400, 6.103515625e-5), (0x8001, -5.960464477539063e-8),
            (0x0200, 3.0517578125e-5), (0x7c00, f32::INFINITY), (0xfc00, f32::NEG_INFINITY)] {
            assert_eq!(half_to_f32(h), f.to_bits(), "{h:#06x}");
        }
        assert!(f32::from_bits(half_to_f32(0x7e00)).is_nan());
        // every half: exact against an f64 reference for finite values
        for h in 0..=0xffffu16 {
            let (e, m) = ((h >> 10) & 0x1f, (h & 0x3ff) as f64);
            if e == 0x1f { continue; }
            let v = if e == 0 { m * 2f64.powi(-24) } else { (1.0 + m / 1024.0) * 2f64.powi(e as i32 - 15) };
            let v = if h & 0x8000 != 0 { -v } else { v };
            assert_eq!(f32::from_bits(half_to_f32(h)) as f64, v, "{h:#06x}");
        }
    }

    #[test]
    fn const_block_commit() {
        let b2: Vec<u8> = 0.25f32.to_le_bytes().iter().copied().chain([0; 4]).collect();
        let mut b1 = vec![0u8; 160];
        b1[148..150].copy_from_slice(&0x39c1u16.to_le_bytes()); // half 0.71923828125
        let blk = ConstBlock { words: vec![ConstSrc::F32 { binding: 2, byte: 0 }, ConstSrc::HalfToF32 { binding: 1, byte: 148 }] };
        let bound = |i: u32| match i { 1 => Some(BoundBuf { bytes: &b1, gpu_writable: false }), 2 => Some(BoundBuf { bytes: &b2, gpu_writable: false }), _ => None };
        assert_eq!(commit_const_block(&blk, &bound).unwrap(), vec![0.25f32.to_bits(), 0.71923828125f32.to_bits()]);
        let e = |b: ConstBlock| commit_const_block(&b, &bound).unwrap_err();
        // a shader constant needs no buffer (the 1.0 of a moved channel, compiler varying::select_pixel)
        let k = ConstBlock { words: vec![ConstSrc::HalfToF32 { binding: 1, byte: 148 }, ConstSrc::Bits(0x3f80_0000)] };
        assert_eq!(commit_const_block(&k, &bound).unwrap()[1], 0x3f80_0000);
        assert!(e(ConstBlock { words: vec![ConstSrc::F32 { binding: 2, byte: 2 }] }).contains("aligned"));
        assert!(e(ConstBlock { words: vec![ConstSrc::HalfToF32 { binding: 1, byte: 159 }] }).contains("aligned"));
        assert!(e(ConstBlock { words: vec![ConstSrc::F32 { binding: 2, byte: 8 }] }).contains("outside"));
        assert!(e(ConstBlock { words: vec![ConstSrc::F32 { binding: 3, byte: 0 }] }).contains("nothing bound"));
        let w = |i: u32| (i == 2).then(|| BoundBuf { bytes: &b2, gpu_writable: true });
        assert!(commit_const_block(&ConstBlock { words: vec![ConstSrc::F32 { binding: 2, byte: 0 }] }, &w).unwrap_err().contains("written by the GPU"));
        assert!(e(ConstBlock { words: vec![ConstSrc::F32 { binding: 2, byte: 0 }; 8] }).contains("refused"));
    }

    #[test]
    fn frag_job_rules() {
        let j = |n: usize, offs: Vec<u32>, ao: u32| frag_job(&FragJob { lits: vec![0; n], ubo: (0x80_0037_2000, offs), desc: 0x80_0002_0c00, desc_ao: ao, shared_lits: vec![0; 6], vs_outputs: 4, doutu: n > 0 });
        // blurBL: 27 literals to ao 0x28, 7 uniform words from offset 8 to ao 0x1f, descriptor 7 words to ao 0x18
        let p = j(27, (0..7).map(|i| 8 + 4 * i).collect(), 0x18).unwrap();
        assert_eq!(p.frag, vec![Dma { src: Src::Va(0x80_0037_2008), dst: 0x1f, words: 7 }, Dma { src: Src::Lit(0), dst: 0x28, words: 27 }, Dma { src: Src::Va(0x80_0002_0c00), dst: 0x18, words: 7 }]);
        // fin: no literals, no DOUTU, bias + h to sh 7/8, descriptor to sh 0; elsewhere refused
        let f = |ao: u32, offs: Vec<u32>| frag_job(&FragJob { lits: vec![], ubo: (0x80_0037_2000, offs), desc: 0x80_0002_0c00, desc_ao: ao, shared_lits: vec![0; 6], vs_outputs: 8, doutu: false });
        let p = f(0, vec![0, 4]).unwrap();
        assert_eq!(p.frag, vec![Dma { src: Src::Va(0x80_0037_2000), dst: 7, words: 2 }, Dma { src: Src::Va(0x80_0002_0c00), dst: 0, words: 7 }]);
        assert!(f(2, vec![0, 4]).unwrap_err().contains("fin form"));
        assert!(f(0, vec![0, 4, 8]).unwrap_err().contains("fin form"));
        assert!(j(39, vec![0, 4, 8], 2).unwrap_err().starts_with("refused"));
        assert!(j(26, vec![0, 4, 8], 2).unwrap_err().starts_with("refused"));
        assert!(j(3, vec![0, 8], 2).unwrap_err().starts_with("refused"));
        assert!(j(3, (0..8).map(|i| 4 * i).collect(), 2).unwrap_err().starts_with("refused"));
    }

    #[test]
    fn term_extent_sizes() {
        assert_eq!(term_extent(32, 32), 0);
        assert_eq!(term_extent(780, 1740), 0x0060_0036);
        assert_eq!(term_extent(1080, 2410), 0x0084_004b);
        assert_eq!(term_extent(100, 36), 0x000c_0001);
        assert_eq!(term_extent(2400, 1080), 0x0128_0021);
        assert_eq!(term_extent(32, 192), 5);
    }

    #[test]
    fn frag_block_sizes() {
        let c = FragDma { src: 0x80_0037_5020, dst: 1, words: 4 };
        let l = FragDma { src: 0x80_0037_5100, dst: 5, words: 4 };
        let u = 0xe0_0024_9680;
        assert_eq!(frag_block(&[c], Some((u, 2))), vec![0x0037_5020, 0x80, 0x9000_2004, 0, 0x925a0, 2]);
        assert_eq!(r4(frag_block(&[c, l], Some((u, 2))).len()), 12);
        assert_eq!(r4(frag_block(&[], Some((u, 2))).len()), 4);
        // cap19 A/B/C: colour 4 words to 2, literals 2 words to ao 8 (ctrl 0x90010002), DOUTU (0x30); B_premul: literals only, no DOUTU (0x10)
        let a = frag_block(&[FragDma { src: 0x80_0037_6020, dst: 2, words: 4 }, FragDma { src: 0x80_0037_6100, dst: 8, words: 2 }], Some((u, 2)));
        assert_eq!((a[2], a[3], r4(a.len())), (0x1000_4004, 0x9001_0002, 12));
        assert_eq!(frag_block(&[FragDma { src: 0x80_0037_6100, dst: 2, words: 4 }], None), vec![0x0037_6100, 0x80, 0x9000_4004]);
        assert_eq!(ubo_records(&[(0x80_0037_2000, 0x40)]), vec![0x0037_2000, 0x80, 0x40, 0]);
    }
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
    #[test]
    fn blended_first_draw() {
        // capst d_b3_first: ISPA 022e0f00 at 0x8000375118 (state0 + 8), colour DMA 90004004 (ao 2)
        let d = DrawIn { push: [0; 7], colour: [0; 4], count: 3, first: 0, index: None, scissor: None, viewport: None, vertex_offset: 0 };
        let p = Programs::vendor32();
        let pipe = Pipe { blend: true, ..Pipe::of(&p) };
        let o = layout_ext(&[d], &[DrawExt { pipe: 0, bindings: vec![], new_push: true }], &[pipe], &p);
        assert_eq!(o.state0.0 + 8, 0x80_0037_5118);
        assert!(o.objects.iter().any(|x| x.0 == o.state0.0 + 8 && x.1 == [0x022e_0f00]));
    }
}

// ---------------------------------------------------------------- operands of one captured draw (own inputs)

/// What a compiled program pair brings to one draw, read from a capture or from a compiler: the pipe (USC entries,
/// PDS code words, 0xed entry), the draw (push block, count) and the program data ([`DrawProg`]). The layout rules
/// (`layout_prog`, `passes::blur_pass`) build everything else. A generated program is dropped in by replacing
/// `prog.lits`, `prog.frag` and `pipe.usc_frag`; several vertex attributes / a uniform-buffer matrix by `prog.shared`
/// and `ext.bindings`.
#[derive(Clone, Debug)]
pub struct Operands {
    pub draw: DrawIn,
    pub ext: DrawExt,
    pub pipe: Pipe,
    pub prog: DrawProg,
    pub programs: Programs,
}

/// Slot positions (address pair, control) of n DOUTDs, then DOUTU (pair, control) if `u`; and the block length.
fn dma_slots(n: usize, u: bool) -> (Vec<(usize, usize)>, Option<(usize, usize)>, usize) {
    let mut used: Vec<bool> = Vec::new();
    let mut put = |k: usize| {
        let mut i = 0;
        while (0..k).any(|j| used.get(i + j) == Some(&true)) || (k == 2 && i % 2 == 1) {
            i += 1;
        }
        if used.len() < i + k {
            used.resize(i + k, false);
        }
        for j in 0..k {
            used[i + j] = true;
        }
        i
    };
    let d: Vec<(usize, usize)> = (0..n).map(|_| (put(2), put(1))).collect();
    let uu = u.then(|| (put(2), put(1)));
    (d, uu, used.len())
}

/// A PDS data block as (dst, words, source address) per DOUTD and the DOUTU (usc word, hi), if any.
pub fn decode_pds_data(w: &[u32]) -> Option<(Vec<(u32, u32, u64)>, Option<(u32, u32)>)> {
    for n in (1..5).rev() {
        for u in [true, false] {
            let (d, uu, len) = dma_slots(n, u);
            if len > w.len() {
                continue;
            }
            let ok = d.iter().enumerate().all(|(i, &(_, c))| w[c] >> 28 & 1 == 1 && (w[c] >> 31 == 1) == (i + 1 == n))
                && w[len..(len.div_ceil(4) * 4).min(w.len())].iter().all(|&x| x == 0)
                && uu.map_or(true, |(a, c)| w[c] == 0 && w[a] != 0 && w[a] >> 28 == 0);
            if ok {
                let l = d.iter().map(|&(a, c)| (w[c] >> 13 & 0x1fff, w[c] & 0xfff, w[a] as u64 | (w[a + 1] as u64) << 32)).collect();
                return Some((l, uu.map(|(a, _)| (w[a], w[a + 1]))));
            }
        }
    }
    None
}

/// The operands of draw 0 of a one-draw capture whose VDM stream is at `stream` (`rd(va, words)` reads memory).
/// Only the compiled programs' side is read: USC entries, PDS code words, DMA destinations / sizes, literal contents,
/// descriptor addresses, the push block, the constants and PDS data bases.
pub fn operands_from(rd: &dyn Fn(u64, usize) -> Option<Vec<u32>>, stream: u64) -> Result<Operands, String> {
    let r = |a: u64, n: usize| rd(a, n).ok_or(format!("{a:#x} (+{n} words) not in the input"));
    let s = r(stream, 40)?;
    let vs_outputs = (2..=16).find(|&n| vertex_header(n) == Some(s[20])).ok_or(format!("vertex header {:08x}", s[20]))?;
    let st = GEN + ((s[18] as u64) << 2);
    let full = r(st, 23)?;
    let (sh_off, fs_off, vs_off) = (s[4], full[4], s[24]);
    let vsb = r(PDS + vs_off as u64, 4)?;
    let (fl, fu) = decode_pds_data(&r(PDS + fs_off as u64, 16)?).ok_or("fragment PDS data not decoded")?;
    let (sl, su) = decode_pds_data(&r(PDS + sh_off as u64, 16)?).ok_or("shared PDS data not decoded")?;
    let consts = sl[0].2; // the shared block's first DMA is the push block
    let mut lits: Vec<(u64, u32)> = fl.iter().chain(&sl).filter(|x| x.2 >= consts + 0x100 && x.2 < st).map(|x| (x.2, x.1)).collect();
    lits.sort();
    lits.dedup_by_key(|x| x.0);
    let src = |a: u64| {
        if a >= consts && a < consts + 0x100 {
            Src::Push((a - consts) as u32)
        } else if let Some(i) = lits.iter().position(|x| x.0 == a) {
            Src::Lit(i)
        } else {
            Src::Va(a)
        }
    };
    let dmas = |l: &Vec<(u32, u32, u64)>| l.iter().map(|&(d, w, a)| Dma { src: src(a), dst: d, words: w }).collect::<Vec<_>>();
    let mut lw = Vec::new();
    for &(a, n) in &lits {
        lw.push(r(a, n as usize)?);
    }
    let prog = DrawProg { lits: lw, frag: dmas(&fl), frag_doutu: fu.is_some(), shared: Some(dmas(&sl)), vs_outputs };
    let mut programs = Programs::vendor32();
    programs.consts = consts;
    programs.pds_data = PDS + vs_off as u64;
    let pipe = Pipe {
        sh_code: s[2],
        vs_code: s[22],
        usc_vs: USC + ((vsb[2] as u64) << 2),
        usc_sh: USC + ((su.ok_or("shared block without DOUTU")?.0 as u64) << 2),
        usc_frag: USC + ((fu.map_or(0x925a0, |u| u.0) as u64) << 2),
        ed: full[5] & 0xfff,
        blend: false,
        fetch: false,
        literals: [0; 4],
    };
    let draw = DrawIn {
        push: r(consts, 7)?.try_into().unwrap(),
        colour: r(consts + 0x20, 4)?.try_into().unwrap(),
        count: 3,
        first: 0,
        index: None,
        scissor: None,
        viewport: None,
        vertex_offset: 0,
    };
    Ok(Operands { draw, ext: DrawExt { pipe: 0, bindings: vec![], new_push: true }, pipe, prog, programs })
}
