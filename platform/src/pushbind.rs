//! The push block of any metal2vulkan render pipeline, written for one of the guest's draws.
//!
//! The vendor compiles a pipeline through a 16x16 scratch draw and Smelt takes that draw from GPU memory. What makes it the
//! scratch draw's and not the guest's is the push block: 256 bytes that hold the addresses, bounds, handles and small numbers
//! metal2vulkan gave the two shaders. metal2vulkan says itself which bytes hold what (`PipelineInterface::push`), so no
//! knowledge of the shader is needed. [`write()`] makes the whole block from that description ([`Push`]) and the guest's resources
//! at our addresses ([`Bound`]). [`locate`] finds the scratch draw's block and checks that the description is its program's.
//!
//! No iDroid type is used here: the caller translates its record.
//!
//! Source: metal2vulkan `lower/push.rs` (`place`, `tail_layout`: the offsets), `pipeline/sym.rs` (`PushField`: the meanings),
//! runtime `render.rs` (`draws`) and `render_encoder.rs` (`fill_push`: the values). `fill_push` sets the block to zero before it
//! writes the fields, so every byte no field covers is zero: the holes and the tail word.
//!
//! What each kind was seen with in the dumps of shadow103 and shadow104 (tests in `grabs`): 16 scratch draws, and 443 different
//! blocks of iOS's own draws that load the bytes one of our descriptions names. 430 of those hold what it says; the other 13
//! belong to pipelines we have no description of, or are not push blocks.
//!
//! | kind | here | seen |
//! |---|---|---|
//! | buffer address less 2^31 | written | 625 values |
//! | bounds {bind offset, length} | written | 27 values; address less offset is always page-aligned |
//! | texture {element, word} | written | 7 words |
//! | sampler {element, word} | written | words 0 and 6 (and 7, in a glass background's block) |
//! | holes, tail word | zero | always zero |
//! | zero range's address | kept | one value, the device's |
//! | constexpr sampler's element | kept | many values: the vendor's own sampler, which the scratch job has at that element |
//! | fetched colour | kept, only as "in place" (bit 31 alone) | that value alone |
//! | anything else, or a parameter block in memory | refused by name | never |

use std::collections::BTreeMap;

/// The bytes of the block the vendor's commands give every draw.
pub const WINDOW: u32 = 256;
/// What a pushed buffer address is less than the address (`address_word`).
const BIAS: u64 = 1 << 31;
/// A fetched colour read in place, through the pass's own attachment (metal2vulkan `docs/RESOURCE-ID.md`).
pub const IN_PLACE: u32 = 1 << 31;
/// Elements of the image arrays a handle names: 1 to 65535. 0 is nil.
const IMAGES: u32 = 0x1_0000;
/// Elements of the sampler arrays a handle names: 1 to 3999.
const SAMPLERS: u32 = 4000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Stage {
    Vertex,
    Fragment,
}

/// What a field holds. A slot is the Metal index in the field's stage.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    /// 8 bytes: the address of the bound byte (the buffer's plus the bind offset) less 2^31. The address must be a multiple of
    /// `mask + 1`.
    Buffer { slot: u32, mask: u64 },
    /// 8 bytes: the bind offset and the buffer's length.
    Bounds { slot: u32 },
    /// 8 bytes: the texture's element and its word.
    Texture { slot: u32 },
    /// 8 bytes: the sampler's element and its word.
    Sampler { slot: u32 },
    /// 8 bytes: the address of 16 zero bytes, which a load outside its buffer reads. Not less 2^31.
    ZeroAddress,
    /// 4 bytes: the element of a sampler the shader itself states.
    ConstexprSampler,
    /// 4 bytes: how `[[color(n)]]` is read.
    FetchedColor { color: u32 },
    /// Any other kind, by its name: refused.
    Other(&'static str),
}

impl Kind {
    fn size(self) -> u32 {
        match self {
            Kind::ConstexprSampler | Kind::FetchedColor { .. } | Kind::Other(_) => 4,
            _ => 8,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Field {
    pub stage: Stage,
    /// Byte offset in the push block.
    pub offset: u32,
    pub kind: Kind,
}

/// A vertex buffer the fixed-function fetch reads: its Vulkan binding, Metal index and stride (`None`: set at each bind). Not
/// in the push block; here because it comes from the same description and the vertex fetch needs it next.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Binding {
    pub binding: u32,
    pub slot: u32,
    pub stride: Option<u32>,
}

/// A pipeline's push block as metal2vulkan describes it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Push {
    /// The block's bytes both stages read.
    pub len: u32,
    /// Each stage's bytes `[start, end)`, its tail included: vertex, fragment.
    pub ranges: [Option<(u32, u32)>; 2],
    pub fields: Vec<Field>,
    /// The length of the parameter block in memory a stage's other fields are in, where they do not fit. Refused.
    pub blocks: [Option<u32>; 2],
    pub bindings: Vec<Binding>,
}

/// A bound buffer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Buffer {
    /// Our GPU address of the byte at the bind offset.
    pub address: u64,
    /// The bind offset: how many of the buffer's bytes our memory holds before `address`.
    pub offset: u64,
    /// The buffer's whole length.
    pub length: u64,
}

/// A texture or a sampler: its element in our job's arrays and metal2vulkan's word of it (`TextureWord`, `SamplerWord`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Handle {
    pub element: u32,
    pub word: u32,
}

/// What a draw has bound, by stage and Metal index.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Bound {
    pub buffers: BTreeMap<(Stage, u32), Buffer>,
    pub textures: BTreeMap<(Stage, u32), Handle>,
    pub samplers: BTreeMap<(Stage, u32), Handle>,
}

/// Where a word of the block comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum From {
    /// From the guest's resources.
    Guest,
    /// From the scratch draw, and why that is right for the guest's draw too.
    Scratch(&'static str),
    /// No field: `fill_push` leaves it zero.
    Zero,
}

/// The device's zero range is one for its whole life, and the scratch job has the page.
pub const KEEP_ZERO: &str = "the device's zero range";
/// The scratch job holds the vendor's own sampler at that element.
pub const KEEP_CONSTEXPR: &str = "the shader's own sampler";
/// The colour is read from the tile, whatever the target.
pub const KEEP_IN_PLACE: &str = "read in place";

/// Why there is no block for a draw. The name before the colon is the class a counter uses.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// A kind of field with no captured value.
    Field(&'static str),
    /// Fields in a parameter block in memory: no capture has one.
    ParameterBlock(Stage),
    /// The draw reads a slot nothing is bound at. metal2vulkan gives a buffer its nil buffer's address, which our job lacks.
    NotBound(Stage, &'static str, u32),
    /// The buffer's address is not a multiple of what the shader takes it to be.
    Misaligned { stage: Stage, slot: u32, address: u64, mask: u64 },
    /// A buffer longer than metal2vulkan's 2 GiB, or bound past its end.
    Buffer { stage: Stage, slot: u32, offset: u64, length: u64 },
    /// An element outside the arrays a handle names.
    Element { stage: Stage, what: &'static str, slot: u32, element: u32 },
    /// The scratch draw's word is not one that can be kept.
    Scratch { what: &'static str, offset: u32, value: u64 },
    /// The description contradicts itself.
    Description(String),
    /// The scratch draw's program does not read the bytes the description gives it: it is another pipeline's.
    OtherProgram(String),
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Refusal::Field(k) => write!(f, "push-field: {k} (no capture)"),
            Refusal::ParameterBlock(s) => write!(f, "push-parameter-block: {s:?} (no capture)"),
            Refusal::NotBound(s, what, slot) => write!(f, "push-not-bound: {s:?} {what} {slot}"),
            Refusal::Misaligned { stage, slot, address, mask } => {
                write!(f, "push-misaligned: {stage:?} buffer {slot} at {address:#x}, the shader takes a multiple of {}", mask.wrapping_add(1))
            }
            Refusal::Buffer { stage, slot, offset, length } => write!(f, "push-buffer: {stage:?} buffer {slot}, offset {offset} of {length} bytes"),
            Refusal::Element { stage, what, slot, element } => write!(f, "push-element: {stage:?} {what} {slot} at element {element}"),
            Refusal::Scratch { what, offset, value } => write!(f, "push-scratch: {what} at +{offset:#x} holds {value:#x}"),
            Refusal::Description(w) => write!(f, "push-description: {w}"),
            Refusal::OtherProgram(w) => write!(f, "push-other-program: {w}"),
        }
    }
}

/// A draw's push block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block {
    /// The first `Push::len` bytes, as words.
    pub words: Vec<u32>,
    /// Where each comes from.
    pub from: Vec<From>,
}

/// The push block of a draw with `bound`, of a pipeline described by `push`. `scratch`: the block of the pipeline's scratch
/// draw, for the fields that stay as they are.
pub fn write(push: &Push, bound: &Bound, scratch: &[u32]) -> Result<Block, Refusal> {
    check(push)?;
    let n = push.len as usize / 4;
    let old = scratch.get(..n).ok_or_else(|| Refusal::Description(format!("{} words of the scratch block, {n} needed", scratch.len())))?;
    let mut out = Block { words: vec![0; n], from: vec![From::Zero; n] };
    for &Field { stage, offset, kind } in &push.fields {
        let at = offset as usize / 4;
        let pair = |lo: u32, hi: u32| lo as u64 | (hi as u64) << 32;
        let buffer = |slot: u32| -> Result<Buffer, Refusal> {
            let b = *bound.buffers.get(&(stage, slot)).ok_or(Refusal::NotBound(stage, "buffer", slot))?;
            // `bounds`: "No buffer is longer than 2 GiB, so both fit".
            if b.length > BIAS || b.offset > b.length {
                return Err(Refusal::Buffer { stage, slot, offset: b.offset, length: b.length });
            }
            Ok(b)
        };
        let handle = |of: &BTreeMap<(Stage, u32), Handle>, what: &'static str, slot: u32, end: u32| -> Result<u64, Refusal> {
            let h = *of.get(&(stage, slot)).ok_or(Refusal::NotBound(stage, what, slot))?;
            if h.element == 0 || h.element >= end {
                return Err(Refusal::Element { stage, what, slot, element: h.element });
            }
            Ok(pair(h.element, h.word))
        };
        let (value, from) = match kind {
            Kind::Buffer { slot, mask } => {
                let b = buffer(slot)?;
                if b.address & mask != 0 {
                    return Err(Refusal::Misaligned { stage, slot, address: b.address, mask });
                }
                (b.address.wrapping_sub(BIAS), From::Guest)
            }
            Kind::Bounds { slot } => {
                let b = buffer(slot)?;
                (pair(b.offset as u32, b.length as u32), From::Guest)
            }
            Kind::Texture { slot } => (handle(&bound.textures, "texture", slot, IMAGES)?, From::Guest),
            Kind::Sampler { slot } => (handle(&bound.samplers, "sampler", slot, SAMPLERS)?, From::Guest),
            Kind::ZeroAddress => {
                let v = pair(old[at], old[at + 1]);
                if v >> 32 != 0x80 || v % 16 != 0 {
                    return Err(Refusal::Scratch { what: "the zero range's address", offset, value: v });
                }
                (v, From::Scratch(KEEP_ZERO))
            }
            Kind::ConstexprSampler => {
                let v = old[at];
                if v == 0 || v >= SAMPLERS {
                    return Err(Refusal::Scratch { what: "the shader's own sampler", offset, value: v.into() });
                }
                (v.into(), From::Scratch(KEEP_CONSTEXPR))
            }
            // Any other value is an element of the image array: the colour copied to a texture, which our job does not do.
            Kind::FetchedColor { .. } => {
                let v = old[at];
                if v != IN_PLACE {
                    return Err(Refusal::Scratch { what: "a colour not read in place", offset, value: v.into() });
                }
                (v.into(), From::Scratch(KEEP_IN_PLACE))
            }
            Kind::Other(name) => return Err(Refusal::Field(name)),
        };
        for k in 0..kind.size() as usize / 4 {
            out.words[at + k] = (value >> (32 * k)) as u32;
            out.from[at + k] = from;
        }
    }
    Ok(out)
}

/// The description holds together: every field inside its stage's bytes, aligned, over no other, and all in the block.
fn check(push: &Push) -> Result<(), Refusal> {
    if let Some(s) = [Stage::Vertex, Stage::Fragment].into_iter().find(|&s| push.blocks[s as usize].is_some()) {
        return Err(Refusal::ParameterBlock(s));
    }
    let no = |w: String| Err(Refusal::Description(w));
    if push.len > WINDOW || push.len % 4 != 0 {
        return no(format!("{} bytes", push.len));
    }
    let mut taken = [false; WINDOW as usize / 4];
    for f in &push.fields {
        // Of a kind we do not know the size either.
        if let Kind::Other(name) = f.kind {
            return Err(Refusal::Field(name));
        }
        let (start, end) = (f.offset, f.offset.saturating_add(f.kind.size()));
        let inside = push.ranges[f.stage as usize].is_some_and(|(a, b)| a <= start && end <= b && b <= push.len);
        if !inside || start % f.kind.size() != 0 {
            return no(format!("{:?} {:?} at {start}..{end}, stage {:?}, block of {}", f.stage, f.kind, push.ranges[f.stage as usize], push.len));
        }
        for t in &mut taken[start as usize / 4..end as usize / 4] {
            if std::mem::replace(t, true) {
                return no(format!("two fields at {start}"));
            }
        }
    }
    Ok(())
}

impl Push {
    /// The bytes of the block `stage`'s program loads: from its first field to its end, tail included. `None`: it pushes nothing.
    pub fn loads(&self, stage: Stage) -> Option<(u32, u32)> {
        let first = self.fields.iter().filter(|f| f.stage == stage).map(|f| f.offset).min()?;
        self.ranges[stage as usize].map(|(_, end)| (first, end))
    }
}

/// The scratch draw's push block, found: its address, and whether some program leaves out the first of its stage's fields.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Located {
    pub block: u64,
    pub short: bool,
}

/// The address of the scratch draw's push block. `vertex` and `fragment`: the first DMA of the shared PDS program (the vertex
/// stage's push) and of the fragment stage's PDS program, as (source address, words); `None` where a program has none.
///
/// The vendor's compiler loads each stage's bytes up to the end metal2vulkan states, from the first field on, or from a later one where the
/// shader has no use for those before it: of 370 pipelines of iOS's own in the grabs 358 load all of a description, 6 leave out its first field
/// (fixed_frag's buffer at 48, a colour at 8), which their blocks hold all the same, and 6 fit none. A program cached under a pipeline that pushes other bytes is refused
/// here. Two descriptions can name the same bytes with other fields in them: this does not replace a right key, and where fields are left out
/// ([`Located::short`]) the block must be looked at too ([`scratch_block`]).
pub fn locate(push: &Push, vertex: Option<(u64, u32)>, fragment: Option<(u64, u32)>) -> Result<Located, Refusal> {
    let mut at: Option<Located> = None;
    for (stage, dma) in [(Stage::Vertex, vertex), (Stage::Fragment, fragment)] {
        let want = push.loads(stage);
        let other = || Refusal::OtherProgram(format!("{stage:?} program loads {dma:x?}, the description's bytes are {want:?}"));
        let (va, words, first, end) = match (dma, want) {
            (None, None) => continue,
            (Some((va, words)), Some((first, end))) => (va, words, first, end),
            _ => return Err(other()),
        };
        let from = words.checked_mul(4).and_then(|n| end.checked_sub(n)).ok_or_else(other)?;
        if from != first && !push.fields.iter().any(|f| f.stage == stage && f.offset == from) {
            return Err(other());
        }
        let block = va.checked_sub(from.into()).ok_or_else(other)?;
        if end > push.len || at.is_some_and(|a| a.block != block) {
            return Err(other());
        }
        at = Some(Located { block, short: from != first || at.is_some_and(|a| a.short) });
    }
    at.ok_or_else(|| Refusal::OtherProgram("no stage pushes anything".into()))
}

/// What reims' `render_pipeline::scratch_draw` binds at every index: one zeroed buffer of this length, a 16x16 texture of this format,
/// and one default sampler, whose word is 0.
const SCRATCH_LENGTH: u64 = 1 << 20;
const SCRATCH_FORMAT: u32 = 70;
/// Those at a slot the pipeline is lowered for two planes at (`vendorgrab::grab`).
const SCRATCH_PLANES: u32 = 542;

/// Whether `block` is what the scratch draw of a pipeline described by `push` was given: every field holds what that draw binds, every other
/// byte of the description's is zero.
pub fn scratch_block(push: &Push, block: &[u32]) -> Result<(), Refusal> {
    let mut left = block.get(..push.len as usize / 4).ok_or_else(|| Refusal::Description(format!("{} words of the scratch block", block.len())))?.to_vec();
    let mut buffer = None;
    for f in &push.fields {
        let i = f.offset as usize / 4;
        let no = || Refusal::OtherProgram(format!("{:?} {:?} at +{:#x} of the scratch block is {:08x?}", f.stage, f.kind, f.offset, &block[i..(i + 2).min(block.len())]));
        let pair = || Some(*block.get(i)? as u64 | (*block.get(i + 1)? as u64) << 32);
        let ok = match f.kind {
            Kind::Buffer { .. } => pair().is_some_and(|v| v.wrapping_add(BIAS) >> 32 == 0x80 && *buffer.get_or_insert(v) == v),
            Kind::Bounds { .. } => pair() == Some(SCRATCH_LENGTH << 32),
            Kind::Texture { .. } => pair().is_some_and(|v| v as u32 != 0 && [SCRATCH_FORMAT, SCRATCH_PLANES].contains(&((v >> 48) as u32))),
            Kind::Sampler { .. } => pair().is_some_and(|v| v != 0 && v < SAMPLERS as u64),
            Kind::ZeroAddress => pair().is_some_and(|v| v >> 32 == 0x80 && v % 16 == 0),
            Kind::ConstexprSampler => (1..SAMPLERS).contains(&block[i]),
            Kind::FetchedColor { .. } => block[i] == IN_PLACE,
            Kind::Other(n) => return Err(Refusal::Field(n)),
        };
        if !ok {
            return Err(no());
        }
        left[i..i + f.kind.size() as usize / 4].fill(0);
    }
    match left.iter().position(|&x| x != 0) {
        Some(i) => Err(Refusal::OtherProgram(format!("+{:#x} of the scratch block is {:#x}, no field's", 4 * i, left[i]))),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `"0-44 b2@0 | 44-56 b1@48"`: each stage's bytes, then its fields as kind, slot and offset (b buffer, l bounds, t texture,
    /// s sampler, z zero range, c constexpr sampler, f fetched colour); `-` for a stage that pushes nothing.
    pub(super) fn parse(s: &str) -> Push {
        let mut p = Push::default();
        for (stage, part) in [Stage::Vertex, Stage::Fragment].into_iter().zip(s.split(" | ")) {
            let mut w = part.split(' ');
            let Some((a, b)) = w.next().unwrap().split_once('-').filter(|r| !r.0.is_empty()) else { continue };
            let range = (a.parse().unwrap(), b.parse().unwrap());
            p.ranges[stage as usize] = Some(range);
            p.len = p.len.max(range.1);
            for f in w {
                let (what, offset) = f.split_once('@').unwrap();
                let n = || what[1..].parse().unwrap();
                let kind = match &what[..1] {
                    "b" => Kind::Buffer { slot: n(), mask: 3 },
                    "l" => Kind::Bounds { slot: n() },
                    "t" => Kind::Texture { slot: n() },
                    "s" => Kind::Sampler { slot: n() },
                    "z" => Kind::ZeroAddress,
                    "c" => Kind::ConstexprSampler,
                    "f" => Kind::FetchedColor { color: n() },
                    _ => panic!("{f}"),
                };
                p.fields.push(Field { stage, offset: offset.parse().unwrap(), kind });
            }
        }
        p
    }

    fn all(p: &Push) -> Bound {
        let mut b = Bound::default();
        for f in &p.fields {
            match f.kind {
                Kind::Buffer { slot, .. } | Kind::Bounds { slot } => {
                    b.buffers.insert((f.stage, slot), Buffer { address: 0x80_0001_0010 + 0x1000 * slot as u64, offset: 0x10, length: 0x800 });
                }
                Kind::Texture { slot } => { b.textures.insert((f.stage, slot), Handle { element: 40 + slot, word: 0x500d24 }); }
                Kind::Sampler { slot } => { b.samplers.insert((f.stage, slot), Handle { element: 50 + slot, word: 6 }); }
                _ => {}
            }
        }
        b
    }

    const EDR: &str = "0-8 b2@0 | 8-96 f0@8 b1@16 b5@24 b7@32 t9@40 c@48 z@56 l7@88";

    fn scratch() -> Vec<u32> {
        let mut s = vec![0xdead_beef; 64];
        s[2] = IN_PLACE;
        s[12] = 0xf31;
        s[14..16].copy_from_slice(&[0x0238_6000, 0x80]);
        s
    }

    #[test]
    fn a_block_is_written_whole() {
        let p = parse(EDR);
        let b = write(&p, &all(&p), &scratch()).unwrap();
        // Nothing of the scratch block's filling is left: every word is the guest's, kept with a reason, or zero.
        assert_eq!(b.words, [0x8001_2010, 0x7f, IN_PLACE, 0, 0x8001_1010, 0x7f, 0x8001_5010, 0x7f, 0x8001_7010, 0x7f, 49, 0x500d24, 0xf31, 0,
            0x0238_6000, 0x80, 0, 0, 0, 0, 0, 0, 0x10, 0x800]);
        assert_eq!(b.from[2], From::Scratch(KEEP_IN_PLACE));
        assert_eq!(b.from[12..16], [From::Scratch(KEEP_CONSTEXPR), From::Zero, From::Scratch(KEEP_ZERO), From::Scratch(KEEP_ZERO)]);
        assert_eq!(b.from.iter().filter(|f| **f == From::Guest).count(), 12);
    }

    #[test]
    fn what_is_not_known_is_refused_by_name() {
        let p = parse(EDR);
        let (b, s) = (all(&p), scratch());
        let class = |r: Result<Block, Refusal>| r.unwrap_err().to_string().split(':').next().unwrap().to_owned();
        let bind = |f: &dyn Fn(&mut Bound)| { let mut b = b.clone(); f(&mut b); class(write(&p, &b, &s)) };
        let buffer = |x: Buffer| bind(&|b| { b.buffers.insert((Stage::Fragment, 7), x); });
        assert_eq!(bind(&|b| { b.buffers.remove(&(Stage::Fragment, 5)); }), "push-not-bound");
        // The other stage's buffer of the same index does not count.
        assert_eq!(bind(&|b| { let x = b.buffers.remove(&(Stage::Fragment, 5)).unwrap(); b.buffers.insert((Stage::Vertex, 5), x); }), "push-not-bound");
        assert_eq!(bind(&|b| { b.textures.clear(); }), "push-not-bound");
        assert_eq!(bind(&|b| { b.textures.get_mut(&(Stage::Fragment, 9)).unwrap().element = 0; }), "push-element");
        assert_eq!(bind(&|b| { b.textures.get_mut(&(Stage::Fragment, 9)).unwrap().element = IMAGES; }), "push-element");
        assert_eq!(buffer(Buffer { address: 0x80_0000_0002, offset: 0, length: 16 }), "push-misaligned");
        assert_eq!(buffer(Buffer { address: 0x80_0000_0000, offset: 17, length: 16 }), "push-buffer");
        assert_eq!(buffer(Buffer { address: 0x80_0000_0000, offset: 0, length: BIAS + 1 }), "push-buffer");
        for (word, x) in [(2, 5), (2, IN_PLACE | 5), (12, 0), (12, SAMPLERS), (15, 0x7f), (14, 0x0238_6008)] {
            let mut s = s.clone();
            s[word] = x;
            assert_eq!(class(write(&p, &b, &s)), "push-scratch", "word {word} = {x:#x}");
        }
        let push = |f: &dyn Fn(&mut Push)| { let mut p = p.clone(); f(&mut p); class(write(&p, &b, &s)) };
        assert_eq!(push(&|p| p.fields[3].kind = Kind::Other("TextureLevels")), "push-field");
        assert_eq!(push(&|p| p.blocks[1] = Some(32)), "push-parameter-block");
        assert_eq!(push(&|p| p.fields[2].offset = 28), "push-description");
        assert_eq!(push(&|p| p.fields[2].offset = 24), "push-description");
        assert_eq!(push(&|p| p.fields[0].offset = 8), "push-description");
        assert_eq!(push(&|p| p.len = 92), "push-description");
        assert_eq!(class(write(&p, &b, &s[..20])), "push-description");
    }

    #[test]
    fn a_block_is_located_only_for_its_own_program() {
        let p = parse(EDR);
        const V: Option<(u64, u32)> = Some((0x80_01e1_5000, 2));
        const AT: u64 = 0x80_01e1_5000;
        assert_eq!(locate(&p, V, Some((0x80_01e1_5008, 22))), Ok(Located { block: AT, short: false }));
        // From a later field on, to the same end; not from between two fields.
        assert_eq!(locate(&p, V, Some((AT + 16, 20))), Ok(Located { block: AT, short: true }));
        assert!(locate(&p, V, Some((AT + 12, 21))).is_err());
        for (v, f) in [(V, None), (None, Some((0x80_01e1_5008, 22))), (V, Some((0x80_01e1_5008, 21))), (V, Some((0x80_01e1_5010, 22))), (V, Some((0, 22)))] {
            assert!(matches!(locate(&p, v, f), Err(Refusal::OtherProgram(_))), "{v:x?} {f:x?}");
        }
        assert_eq!(locate(&parse("0-8 b2@0 | -"), V, None), Ok(Located { block: AT, short: false }));
        assert!(matches!(locate(&Push::default(), None, None), Err(Refusal::OtherProgram(_))));
    }
}

/// The scratch draws recorded on the phone (shadow103 and shadow104), whose blocks [`write()`] must give word for word.
#[cfg(test)]
pub(crate) mod grabs {
    use super::tests::parse;
    use super::*;
    use smelt_cmd::snap::Snapshot;
    use std::collections::BTreeSet;

    /// Every description metal2vulkan (0.2.0, the working copy of 2026-12-22) gives the pipelines of three shader pairs, each once:
    /// displayPresent from reims-vgpu's own library, then the 240 fixed_vert_lph_spc + fixed_frag_lph_cph pipelines of our iOS
    /// recording and std_vert0_lph + edr_scale_lph, compiled on the Mac with their recorded constants. None was read from a grab.
    const DESCRIPTIONS: [&str; 36] = [
        "0-64 b0@0 b1@8 z@16 l0@24 l1@56 | 64-104 t0@64 c@72",
        "0-44 b2@0 b3@8 | 44-108 b1@48 b2@56 t3@64 s0@72",
        "0-44 b2@0 b3@8 | 44-100 b2@48 t3@56 s0@64",
        "0-44 b2@0 b3@8 | 44-108 f0@44 b1@48 b2@56 t3@64 s0@72",
        "0-44 b2@0 b3@8 | 44-56 b1@48",
        "0-8 b2@0 | -",
        "0-44 b2@0 b3@8 | 44-92 f0@44 f1@48 b1@56",
        "0-44 b2@0 b3@8 | 44-84 f0@44 b1@48",
        "0-44 b2@0 b3@8 | 44-128 b1@48 b2@56 b5@64 t3@72 t9@80 s0@88 c@96",
        "0-8 b2@0 | 8-52 f0@8 b1@16",
        "0-44 b2@0 b3@8 | 44-128 b1@48 b2@56 b7@64 t3@72 s0@80 z@88 l7@120",
        "0-44 b2@0 b3@8 | -",
        "0-44 b2@0 b3@8 | 44-128 b2@48 b4@56 b7@64 t3@72 s0@80 z@88 l7@120",
        "0-44 b2@0 b3@8 | 44-84 f1@44 b1@48",
        "0-44 b2@0 b3@8 | 44-120 b2@48 b5@56 t3@64 t9@72 s0@80 c@88",
        "0-44 b2@0 b3@8 | 44-112 f0@44 f1@48 b1@56 b7@64 z@72 l7@104",
        "0-44 b2@0 b3@8 | 44-100 f1@44 b2@48 t3@56 s0@64",
        "0-44 b2@0 b3@8 | 44-124 b1@48 b2@56 t3@64 t4@72 s0@80 s1@88",
        "0-44 b2@0 b3@8 | 44-48 f0@44",
        "0-8 b2@0 | 8-16 b1@8",
        "0-44 b2@0 b3@8 | 44-136 b1@48 b2@56 b4@64 b7@72 t3@80 s0@88 z@96 l7@128",
        "0-44 b2@0 b3@8 | 44-104 f0@44 b1@48 b7@56 z@64 l7@96",
        "0-44 b2@0 b3@8 | 44-128 f0@44 b1@48 b2@56 b7@64 t4@72 s1@80 z@88 l7@120",
        "0-44 b2@0 b3@8 | 44-108 f0@44 b1@48 b2@56 t4@64 s1@72",
        "0-44 b2@0 b3@8 | 44-120 f0@44 b2@48 b5@56 t3@64 t9@72 s0@80 c@88",
        "0-44 b2@0 b3@8 | 44-80 f0@44 f1@48",
        "0-44 b2@0 b3@8 | 44-104 b1@48 b5@56 t9@64 c@72",
        "0-44 b2@0 b3@8 | 44-116 f0@44 f1@48 b1@56 b2@64 t3@72 s0@80",
        "0-44 b2@0 b3@8 | 44-48 f1@44",
        "0-44 b2@0 b3@8 | 44-128 f0@44 b1@48 b2@56 b5@64 t3@72 t9@80 s0@88 c@96",
        "0-44 b2@0 b3@8 | 44-128 f0@44 b1@48 b2@56 b7@64 t3@72 s0@80 z@88 l7@120",
        "0-8 b2@0 | 8-12 f0@8",
        "0-8 b2@0 | 8-52 f1@8 b1@16",
        "0-8 b2@0 | 8-64 b1@8 b5@16 t9@24 c@32",
        "0-8 b2@0 | 8-56 b5@8 t9@16 c@24",
        "0-8 b2@0 | 8-96 f0@8 b1@16 b5@24 b7@32 t9@40 c@48 z@56 l7@88",
    ];

    /// Four more pairs of the recording (primitive_image, primitive_gradient, mask_color, mask_accumulate), whose buffers with
    /// bounds iOS binds at offsets.
    const MORE: [&str; 6] = [
        "0-8 b0@0 | 8-88 f0@8 b0@16 b5@24 t0@32 s0@40 z@48 l5@80",
        "0-8 b0@0 | 8-88 f1@8 b0@16 b5@24 t3@32 c@40 z@48 l5@80",
        "0-8 b0@0 | 8-80 b0@8 b5@16 t0@24 s0@32 z@40 l5@72",
        "0-8 b0@0 | 8-80 b0@8 b3@16 t3@24 c@32 z@40 l3@72",
        "0-56 b0@0 b1@8 z@16 l1@48 | 56-112 b0@56 b2@64 z@72 l2@104",
        "0-56 b0@0 b1@8 z@16 l1@48 | 56-104 b2@56 z@64 l2@96",
    ];

    const PDS: u64 = 0xda_0000_0000;
    const GEN: u64 = 0x80_0000_0000;
    const MASK40: u64 = 0xff_ffff_ffff;
    /// metal2vulkan's word of an RGBA8 texture (docs/RESOURCE-ID.md): the format, and per channel the border colours that read 1:
    /// red, green and blue for opaque white, alpha for both opaque ones.
    const RGBA8_WORD: u32 = 70 << 16 | 1 << 2 | 1 << 5 | 1 << 8 | 0b110 << 9;

    /// One scratch draw as its dump has it.
    struct Job {
        /// The first DMA of the vertex and the fragment stage: source and words.
        dma: [Option<(u64, u32)>; 2],
        /// The address the vertex fetch reads, where the pipeline has one: the same zeroed buffer, named outside the block.
        fetch: Option<u64>,
        block: Vec<u32>,
    }

    fn rd<const N: usize>(s: &Snapshot, a: u64) -> [u32; N] {
        let (i, at) = s.find(a, N).unwrap_or_else(|| panic!("{N} words at {a:#x} not in the dump"));
        s.bufs[i].words[at..at + N].try_into().unwrap()
    }

    fn address(w: &[u32]) -> u64 {
        (w[0] as u64 | (w[1] as u64) << 32) & MASK40
    }

    /// The places are `vcown`'s (`stream_of`, `Reach::stream`), read here again: its `find` refuses draws with two textures.
    fn job(s: &Snapshot) -> Job {
        let state = GEN + ((rd::<1>(s, address(&s.parts["TA"][6..8]))[0] as u64) << 3) - 0x90;
        let streams: Vec<&[u32]> = s.bufs.iter().filter(|b| b.va >> 32 == 0xeb).flat_map(|b| b.words.windows(34))
            .filter(|w| w[..2] == [0x0800_0000, 0x0480_0000] && GEN + ((w[18] as u64) << 2) == state).collect();
        let [w] = streams[..] else { panic!("{} streams name the state block {state:#x}", streams.len()) };
        let vertex = rd::<4>(s, PDS + w[4] as u64);
        let block = address(&vertex);
        // The vertex PDS program: `0x400195` is a fetch whose binding is at data word 2 * bits 7..11, less the 4 words preloaded.
        let code = rd::<1>(s, PDS + (w[22] & 0xff_ffff) as u64 * 16)[0];
        let fetch = (code >> 30 == 0 && code >> 4 & 7 == 1).then(|| address(&rd::<2>(s, PDS + w[24] as u64 + 4 * (2 * (code >> 7 & 0xf) as u64 - 4))));
        let entry = {
            let sb = rd::<6>(s, state);
            (rd::<2>(s, 0xed_0000_0000 + (sb[5] & 0xfff) as u64 * 16), PDS + sb[4] as u64)
        };
        let fcode = rd::<1>(s, PDS + ((entry.0[1] as u64) << 8) + (entry.0[0] >> 31) as u64 * 0x80)[0];
        // The fragment program's first DMA is of the block, of the literals behind it (0x100 on), or there is none.
        let fragment = (fcode == 0xf000_1000).then(|| rd::<4>(s, entry.1)).map(|d| (address(&d), d[2] & 0xfff))
            .filter(|d| (block..block + WINDOW as u64).contains(&d.0));
        Job { dma: [Some((block, vertex[2] & 0xfff)), fragment], fetch, block: rd::<64>(s, block).to_vec() }
    }

    /// What was bound, as far as `p` reads it: from the scratch draw's source code, the vertex fetch, and, for what only the block
    /// says (which element each texture and the sampler got, and the buffer where nothing fetches), from `block`.
    fn resources(p: &Push, fetch: Option<u64>, block: &[u32]) -> Bound {
        let mut b = Bound::default();
        let first = |k: fn(&Kind) -> bool| p.fields.iter().find(|f| k(&f.kind)).map(|f| f.offset as usize / 4);
        let buffer = fetch.or_else(|| first(|k| matches!(k, Kind::Buffer { .. })).map(|i| (block[i] as u64 | (block[i + 1] as u64) << 32).wrapping_add(BIAS)));
        let sampler = first(|k| matches!(k, Kind::Sampler { .. })).map(|i| block[i]);
        for f in &p.fields {
            match f.kind {
                Kind::Buffer { slot, .. } => { b.buffers.insert((f.stage, slot), Buffer { address: buffer.unwrap(), offset: 0, length: SCRATCH_LENGTH }); }
                Kind::Texture { slot } => { b.textures.insert((f.stage, slot), Handle { element: block[f.offset as usize / 4], word: RGBA8_WORD }); }
                Kind::Sampler { slot } => { b.samplers.insert((f.stage, slot), Handle { element: sampler.unwrap(), word: 0 }); }
                _ => {}
            }
        }
        b
    }

    /// All 64 words the draw is given, for a pipeline described by `p`.
    fn predict(p: &Push, j: &Job, block: &[u32]) -> Result<Vec<u32>, Refusal> {
        locate(p, j.dma[0], j.dma[1])?;
        let mut w = write(p, &resources(p, j.fetch, block), block)?.words;
        w.resize(WINDOW as usize / 4, 0);
        Ok(w)
    }

    /// Every recorded grab (shadow101 to shadow104), by name; none where the data is absent. Read once for all tests and never changed: they are 0.84 GB, and a
    /// copy for each of eight tests side by side was most of the 10 GB the suite took.
    pub(crate) fn grabs() -> &'static [(String, Snapshot)] {
        static ALL: std::sync::OnceLock<Vec<(String, Snapshot)>> = std::sync::OnceLock::new();
        ALL.get_or_init(|| {
            let Ok(p) = std::env::var("PVRSP") else { return vec![] };
            let mut v: Vec<_> = ["shadow101", "shadow102", "shadow103", "shadow104"].iter()
                .filter_map(|s| std::fs::read_dir(format!("{p}/hybrid/shadow1/kick/{s}/smelt-grab")).ok()).flatten().flatten().map(|e| e.path()).filter(|d| d.join("tri_va.bin").exists()).collect();
            v.sort();
            v.iter().map(|d| (d.components().rev().step_by(2).take(2).map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join(" "), thin_grab(Snapshot::load_tri(d).unwrap()))).collect()
        })
    }

    fn thin_grab(mut s: Snapshot) -> Snapshot {
        for b in &mut s.bufs { b.words = thin(&b.words) }
        s
    }

    /// `v` again, in new memory whose zero pages stay the kernel's until somebody reads them: the recorded grabs and the jobs' memory are nearly all zeros.
    pub(crate) fn thin<T: Copy + Default + PartialEq>(v: &[T]) -> Vec<T> {
        let page = 0x4000 / size_of::<T>();
        let (zero, mut new) = (vec![T::default(); page], vec![T::default(); v.len()]);
        for (n, v) in new.chunks_mut(page).zip(v.chunks(page)) {
            if *v != zero[..v.len()] { n.copy_from_slice(v) }
        }
        new
    }

    #[test]
    fn a_thin_copy_is_the_same() {
        for n in [0, 1, 0x1000, 0x1001, 0x5003] {
            let mut v = vec![0u32; n];
            assert_eq!(thin(&v), v);
            for i in [0, 0xfff, 0x1000, 0x5002] { if i < n { v[i] = 7 + i as u32 } }
            assert_eq!(thin(&v), v);
        }
    }

    /// Those of shadow103 and shadow104.
    fn dumps() -> Vec<&'static (String, Snapshot)> {
        grabs().iter().filter(|(n, _)| n.ends_with("shadow103") || n.ends_with("shadow104")).collect()
    }

    /// A description without its slots: the scratch draw binds the same buffer and sampler at every index, so its block cannot
    /// tell two that differ in slots alone.
    fn shape(p: &Push) -> Vec<(u32, &'static str)> {
        p.fields.iter().map(|f| (f.offset, match f.kind {
            Kind::Buffer { .. } => "buffer",
            Kind::Bounds { .. } => "bounds",
            Kind::Texture { .. } => "texture",
            Kind::Sampler { .. } => "sampler",
            Kind::ZeroAddress => "zero",
            Kind::ConstexprSampler => "constexpr",
            Kind::FetchedColor { .. } => "colour",
            Kind::Other(n) => n,
        })).collect()
    }

    /// The first description of a recorded compile, from its programs' DMAs and its scratch draw's block; None for a pair not in the tables.
    /// (Which slots hold what is open where two descriptions differ in slots alone.)
    pub(crate) fn describe(c: &crate::manydraws::Compiled) -> Option<Push> {
        use smelt_cmd::multi::{Dma, Src};
        let first = |d: &[Dma]| d.iter().find_map(|d| match d.src { Src::Push(o) => Some((o as u64, d.words)), _ => None });
        let (v, f) = (first(&c.pipeline.shared_dma), first(&c.pipeline.frag_dma));
        DESCRIPTIONS.iter().chain(&MORE).map(|d| parse(d)).find(|p| locate(p, v, f).is_ok_and(|l| !l.short)
            && write(p, &resources(p, None, &c.push), &c.push).is_ok_and(|b| b.words == c.push[..b.words.len()] && c.push[b.words.len()..].iter().all(|&x| x == 0)))
    }

    /// The fixed pair's description whose fragment program iOS's grabs have from the second field on: (0x38, 0xd).
    pub(crate) fn skipped_first() -> Push {
        let mut p = parse(DESCRIPTIONS.iter().find(|d| d.ends_with("44-108 b1@48 b2@56 t3@64 s0@72")).unwrap());
        p.bindings = vec![Binding { binding: 0, slot: 1, stride: Some(48) }];
        p
    }

    /// A block as the scratch draw of `p` is given.
    pub(crate) fn scratch_words(p: &Push) -> Vec<u32> {
        let mut w = vec![0; 64];
        for f in &p.fields {
            let i = f.offset as usize / 4;
            match f.kind {
                Kind::Buffer { .. } => (w[i], w[i + 1]) = (0x8030_0000, 0x7f),
                Kind::Texture { .. } => (w[i], w[i + 1]) = (0xff80, RGBA8_WORD),
                Kind::Sampler { .. } => w[i] = 0xf40,
                _ => unreachable!(),
            }
        }
        w
    }

    /// stroke_lines and stroke_joins, compiled on the Mac as the others: what iOS draws in instances.
    const INSTANCED: &str = "0-56 b0@0 b1@8 z@16 l1@48 | 56-64 b0@56";

    /// The one description whose bytes a pipeline's programs load, for a pipeline taken from iOS's own passes, whose push block is no scratch draw's.
    pub(crate) fn describe_loads(p: &smelt_cmd::multi::Pipeline) -> Option<Push> {
        use smelt_cmd::multi::{Dma, Src};
        let first = |d: &[Dma]| d.iter().find_map(|d| match d.src { Src::Push(o) => Some((o as u64, d.words)), _ => None });
        let (v, f) = (first(&p.shared_dma), first(&p.frag_dma));
        let mut fit = DESCRIPTIONS.iter().chain(&MORE).copied().chain([INSTANCED]).map(parse).filter(|p| locate(p, v, f).is_ok_and(|l| !l.short));
        fit.next().filter(|_| fit.next().is_none())
    }

    /// The offsets follow from the kinds: metal2vulkan's `lower/push.rs`, read and written down again. Each field at the next
    /// multiple of its size; the last bounds or zero range, or else a zero word, 24 bytes above the others; a lone field has no
    /// tail; the fragment stage starts where the vertex stage ends.
    #[test]
    fn the_descriptions_follow_metal2vulkans_layout_rule() {
        for d in DESCRIPTIONS.iter().chain(&MORE) {
            let p = parse(d);
            let mut start = 0u32;
            for stage in [Stage::Vertex, Stage::Fragment] {
                let f: Vec<Field> = p.fields.iter().copied().filter(|f| f.stage == stage).collect();
                let tail = f.iter().rposition(|f| matches!(f.kind, Kind::Bounds { .. } | Kind::ZeroAddress)).filter(|_| f.len() > 1);
                let mut end = start;
                for (i, x) in f.iter().enumerate().filter(|(i, _)| Some(*i) != tail) {
                    let at = end.next_multiple_of(x.kind.size());
                    assert_eq!(x.offset, at, "{d}: field {i}");
                    end = at + x.kind.size();
                }
                if let Some(t) = tail {
                    let at = (end + 24).next_multiple_of(8);
                    assert_eq!(f[t].offset, at, "{d}: tail");
                    end = at + 8;
                } else if f.len() > 1 {
                    end += 24 + 4;
                }
                assert_eq!(p.ranges[stage as usize], (!f.is_empty()).then_some((start, end)), "{d}");
                start = end;
            }
        }
    }

    /// The scratch draw's block is told from another pipeline's by what it holds, not only by the bytes its program loads.
    #[test]
    fn a_scratch_block_is_its_own_descriptions() {
        let all: Vec<Push> = DESCRIPTIONS.iter().map(|d| parse(d)).collect();
        let (mut own, mut others, mut taken) = (0, 0, 0);
        for (name, s) in &dumps() {
            let j = job(s);
            let of: Vec<&Push> = all.iter().filter(|p| predict(p, &j, &j.block).as_ref() == Ok(&j.block)).collect();
            for p in &of { scratch_block(p, &j.block).unwrap_or_else(|e| panic!("{name}: {e}")); own += 1 }
            for p in all.iter().filter(|p| !of.iter().any(|q| shape(q) == shape(p))) {
                others += 1;
                // The bytes and the block together never take another shape's.
                if locate(p, j.dma[0], j.dma[1]).is_ok() && scratch_block(p, &j.block).is_ok() { taken += 1; println!("PUSH {name} also {:?}", shape(p)) }
            }
        }
        println!("PUSH scratch blocks: {own} descriptions of their own, {others} others tried, {taken} taken");
        assert_eq!(taken, 0);
    }

    /// Each of the 16 grabs is explained, all 64 words, by the descriptions of exactly one shape, of its own shader pair.
    #[test]
    fn every_scratch_draws_block_is_predicted_word_for_word() {
        let all: Vec<Push> = DESCRIPTIONS.iter().map(|d| parse(d)).collect();
        let dumps = dumps();
        if dumps.is_empty() { return println!("SKIP: no $PVRSP grabs") }
        let (mut predicted, mut nonzero, mut copied, mut zero) = (0, 0, 0, 0);
        let mut shapes = BTreeSet::new();
        for (name, s) in &dumps {
            let j = job(s);
            let fits: Vec<usize> = (0..all.len()).filter(|&i| predict(&all[i], &j, &j.block).as_ref() == Ok(&j.block)).collect();
            let of: BTreeSet<_> = fits.iter().map(|&i| shape(&all[i])).collect();
            assert_eq!(of.len(), 1, "{name}: {fits:?} explain it");
            let own = |i: usize| match i { 0 => "displayPresentVertex-", 35 => "std_vert0_lph-", _ => "fixed_vert_lph_spc-" };
            assert!(fits.iter().all(|&i| name.contains(own(i))), "{name}: explained by {fits:?}, another pair's");
            shapes.extend(of);
            let p = &all[fits[0]];
            // A word counts as predicted only if changing it in the dump leaves its prediction as it was.
            let copies: Vec<usize> = (0..64).filter(|&k| {
                let mut b = j.block.clone();
                b[k] ^= 0x10;
                predict(p, &j, &b).map(|w| w[k]) != Ok(j.block[k])
            }).collect();
            let n = p.len as usize / 4;
            let mine: Vec<usize> = (0..n).filter(|k| !copies.contains(k)).collect();
            println!("PUSH {name}: {}, {n} words, copied {:x?}, fetched buffer {}", DESCRIPTIONS[fits[0]],
                copies.iter().map(|k| 4 * k).collect::<Vec<_>>(), j.fetch.is_some());
            predicted += mine.len();
            nonzero += mine.iter().filter(|&&k| j.block[k] != 0).count();
            copied += copies.len();
            zero += 64 - n;
            // The copied texture elements are the scratch draw's: 16x16 images, wherever the dump holds the array.
            for f in p.fields.iter().filter(|f| matches!(f.kind, Kind::Texture { .. })) {
                if let Some((i, at)) = s.find(0xf0_4001_0000 + 0x20 * j.block[f.offset as usize / 4] as u64, 4) {
                    let e = &s.bufs[i].words[at..at + 4];
                    assert_eq!(((e[0] >> 27 | (e[1] & 0x3ff) << 5) + 1, (e[1] >> 10 & 0x3fff) + 1), (16, 16), "{name}");
                }
            }
        }
        println!("PUSH {} blocks, {} shapes: {predicted} words predicted ({nonzero} not zero), {copied} copied; {zero} zeros past the blocks", dumps.len(), shapes.len());
        assert_eq!((dumps.len(), shapes.len(), predicted, nonzero, copied), (16, 9, 296, 115, 41));
    }

    /// iOS's own draws in the same dumps, with real offsets, formats and samplers: no prediction (each value is read from the block
    /// first), but what the values are. A block fits a description only if every field holds what its kind may hold and every
    /// other word is zero; then [`write()`] gives it back word for word.
    #[test]
    fn ios_own_blocks_hold_what_the_kinds_say() {
        let all: Vec<Push> = DESCRIPTIONS.iter().chain(&MORE).map(|d| parse(d)).collect();
        let dumps = dumps();
        if dumps.is_empty() { return println!("SKIP: no $PVRSP grabs") }
        let mut seen = std::collections::HashSet::new();
        let (mut fit, mut unfit) = (0, 0);
        let (mut buffers, mut bounds, mut textures, mut samplers) = (BTreeSet::new(), BTreeSet::new(), BTreeSet::new(), BTreeSet::new());
        for (_, s) in &dumps {
            for w in s.bufs.iter().filter(|b| b.va >> 32 == 0xda).flat_map(|b| b.words.windows(16)) {
                // A fragment stage's PDS data followed by the shared program's: {source, size and place} each.
                let dma = |d: &[u32]| (d[1] == 0x80 && matches!(d[2] >> 28, 1 | 9)).then(|| (address(d), d[2] & 0xfff));
                let (Some(f), Some(v)) = (dma(w), dma(&w[12..])) else { continue };
                let Some((i, at)) = s.find(v.0, 64).filter(|_| v.0 % 256 == 0 && f.0 & !0xff == v.0) else { continue };
                let block = &s.bufs[i].words[at..at + 64];
                let programs: Vec<&Push> = all.iter().filter(|p| locate(p, Some(v), Some(f)).is_ok_and(|l| !l.short)).collect();
                if programs.is_empty() || !seen.insert(block.to_vec()) {
                    continue; // another shader pair's
                }
                let long = |o: u32| block[o as usize / 4] as u64 | (block[o as usize / 4 + 1] as u64) << 32;
                let of = |p: &Push| {
                    let mut b = Bound::default();
                    for x in &p.fields {
                        let (v, key) = (long(x.offset), |slot| (x.stage, slot));
                        let handle = Handle { element: v as u32, word: (v >> 32) as u32 };
                        match x.kind {
                            Kind::Buffer { slot, .. } => { b.buffers.insert(key(slot), Buffer { address: v.wrapping_add(BIAS), offset: 0, length: BIAS }); }
                            Kind::Bounds { slot } => if let Some(b) = b.buffers.get_mut(&key(slot)) { (b.offset, b.length) = (v & 0xffff_ffff, v >> 32) },
                            Kind::Texture { slot } => { b.textures.insert(key(slot), handle); }
                            Kind::Sampler { slot } => { b.samplers.insert(key(slot), handle); }
                            _ => {}
                        }
                    }
                    let sane = b.buffers.values().all(|b| b.address >> 32 == 0x80 && (b.length == BIAS || (b.address - b.offset) % 4096 == 0))
                        && b.textures.values().all(|t| t.word & 0xe000 == 0 && t.word >> 16 != 0) && b.samplers.values().all(|s| s.word >> 30 == 0);
                    (sane && write(p, &b, block).is_ok_and(|w| w.words == block[..w.words.len()])).then_some(b)
                };
                let Some(b) = programs.iter().find_map(|p| of(p)) else { unfit += 1; continue };
                fit += 1;
                buffers.extend(b.buffers.values().map(|b| b.address));
                bounds.extend(b.buffers.values().filter(|b| b.length != BIAS).map(|b| (b.offset, b.length)));
                textures.extend(b.textures.values().map(|t| t.word));
                samplers.extend(b.samplers.values().map(|s| s.word));
            }
        }
        println!("PUSH iOS's own: {fit} blocks fit, {unfit} do not; {} addresses, {} bounds {bounds:x?}, texture words {textures:x?}, sampler words {samplers:x?}",
            buffers.len(), bounds.len());
        assert_eq!((fit, unfit, buffers.len(), bounds.len(), textures.len(), samplers.len()), (430, 13, 625, 27, 7, 2));
    }
}
