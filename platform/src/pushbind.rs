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
//! What each kind was seen with (dumps of shadow103 and shadow104, 2026-12-22: 16 scratch draws, and the 506 different push
//! blocks of iOS's own draws in the same dumps, 473 of them explained by the descriptions metal2vulkan gives the pipelines of
//! our iOS recording. Of the other 33, 23 hold a texture's second element, index 65536 and up, and 10 are not explained):
//!
//! | kind | here | seen |
//! |---|---|---|
//! | buffer address less 2^31 | written | 636 values |
//! | bounds {bind offset, length} | written | 15 values; address - offset is page-aligned in all, 9 offsets into one buffer |
//! | texture {element, word} | written | 8 words |
//! | sampler {element, word} | written | words 0, 6, 7 |
//! | holes, tail word | zero | always zero |
//! | zero range's address | kept | one value, the device's |
//! | constexpr sampler's element | kept | 23 values: the vendor's own sampler, which the scratch job has at that element |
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

/// The address of the scratch draw's push block. `vertex` and `fragment`: the first DMA of the shared PDS program (the vertex
/// stage's push) and of the fragment stage's PDS program, as (source address, words); `None` where a program has none.
///
/// The vendor's compiler loads each stage's bytes from the first field to the end metal2vulkan states, so the sources and counts
/// tell whether `push` describes this very program (all 16 scratch draws, and 473 different blocks of iOS's own). A program
/// cached under the wrong pipeline is refused here.
pub fn locate(push: &Push, vertex: Option<(u64, u32)>, fragment: Option<(u64, u32)>) -> Result<u64, Refusal> {
    let mut at = None;
    for (stage, dma) in [(Stage::Vertex, vertex), (Stage::Fragment, fragment)] {
        let want = push.loads(stage);
        let other = || Refusal::OtherProgram(format!("{stage:?} program loads {dma:x?}, the description's bytes are {want:?}"));
        let (va, (first, end)) = match (dma, want) {
            (None, None) => continue,
            (Some((va, words)), Some(w)) if 4 * words == w.1 - w.0 => (va, w),
            _ => return Err(other()),
        };
        let block = va.checked_sub(first.into()).ok_or_else(other)?;
        if end > push.len || at.is_some_and(|a| a != block) {
            return Err(other());
        }
        at = Some(block);
    }
    at.ok_or_else(|| Refusal::OtherProgram("no stage pushes anything".into()))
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
        assert_eq!(locate(&p, V, Some((0x80_01e1_5008, 22))), Ok(0x80_01e1_5000));
        for (v, f) in [(V, None), (None, Some((0x80_01e1_5008, 22))), (V, Some((0x80_01e1_5008, 21))), (V, Some((0x80_01e1_5010, 22))), (V, Some((0, 22)))] {
            assert!(matches!(locate(&p, v, f), Err(Refusal::OtherProgram(_))), "{v:x?} {f:x?}");
        }
        assert_eq!(locate(&parse("0-8 b2@0 | -"), V, None), Ok(0x80_01e1_5000));
        assert!(matches!(locate(&Push::default(), None, None), Err(Refusal::OtherProgram(_))));
    }
}
