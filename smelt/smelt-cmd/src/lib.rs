//! Smelt render commands, built from named fields instead of replayed bytes (milestone M3, command half).
//!
//! Every word a builder writes carries a [`Src`]: a name and how sure we are of it ([`Kind`]). Words we cannot
//! explain are named `UNKNOWN_*` constants with their offset. Code (USC, PDS), whole buffers and the opaque words
//! of the geometry context data are never in this crate: the caller passes them in at run time and the builders
//! patch addresses and sizes into them. Evidence for each field: `pvr/GFX-NOTES.md`, `pvr/TARGET-NOTES.md`.
//!
//! std only, no driver calls: the blocks are plain words. `smelt-kmd` submits them.

pub mod assemble;
pub mod build;
pub mod compute;
pub mod desc;
pub mod draws;
pub mod fixed;
pub mod msaa;
pub mod mtlstate;
pub mod multi;
pub mod passes;
pub mod pairjob;
pub mod pds;
pub mod present;
pub mod size;
pub mod snap;
pub mod texjob;
pub mod texstate;
pub mod upload;
pub mod vfetch;

pub use build::{build, Built};
pub use desc::{Desc, Draw, Format, Layout, Programs, Target, Tiling};

/// How a word's value is known.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Kind {
    /// Seen directly in captures (an address we placed, a value that follows what we asked for).
    Measured,
    /// A formula fitted to the captured sizes (TARGET-NOTES.md 6.2 [fit]).
    Fit,
    /// Inferred, not checked by a capture that varied it.
    Guess,
    /// A named field sharing its word with bits of an `UNKNOWN_*` constant (not counted as understood).
    Partial,
    /// A constant whose meaning is not known (an `UNKNOWN_*` constant).
    Unknown,
    /// Taken from the caller's data (program offsets, undecoded context words).
    Input,
}

/// Name and kind of one written word.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Src {
    pub kind: Kind,
    pub name: &'static str,
}

/// A word whose meaning is not known: its name, byte offset in its block and the constant value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Unknown {
    pub name: &'static str,
    pub off: usize,
    pub value: u32,
}

/// Declares `UNKNOWN_*` constants: `NAME @ offset = value`.
#[macro_export]
macro_rules! unknowns {
    ($($(#[$m:meta])* $n:ident @ $o:literal = $v:literal),* $(,)?) => {
        $($(#[$m])* pub const $n: $crate::Unknown = $crate::Unknown { name: stringify!($n), off: $o, value: $v };)*
    };
}

/// One command, context data block or buffer range, in 32-bit words, with the source of every written word.
#[derive(Clone, Debug)]
pub struct Block {
    pub name: &'static str,
    pub words: Vec<u32>,
    pub src: Vec<Option<Src>>,
}

/// Non-zero words of a block by how they are known.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Coverage {
    pub measured: usize,
    pub fit: usize,
    pub guess: usize,
    pub partial: usize,
    pub unknown: usize,
    pub input: usize,
    /// Non-zero words nobody named (must stay 0; a test checks it).
    pub untagged: usize,
}

impl Coverage {
    pub fn understood(&self) -> usize {
        self.measured + self.fit + self.guess
    }
    pub fn nonzero(&self) -> usize {
        self.understood() + self.partial + self.unknown + self.input + self.untagged
    }
    pub fn add(&mut self, o: &Coverage) {
        self.measured += o.measured;
        self.fit += o.fit;
        self.guess += o.guess;
        self.partial += o.partial;
        self.unknown += o.unknown;
        self.input += o.input;
        self.untagged += o.untagged;
    }
}

impl Block {
    /// A zeroed block of `bytes` bytes (a multiple of 4).
    pub fn new(name: &'static str, bytes: usize) -> Block {
        Block { name, words: vec![0; bytes / 4], src: vec![None; bytes / 4] }
    }
    pub fn len_bytes(&self) -> usize {
        self.words.len() * 4
    }
    /// Writes the 32-bit word at byte offset `off`.
    pub fn set(&mut self, off: usize, v: u32, kind: Kind, name: &'static str) {
        self.words[off / 4] = v;
        self.src[off / 4] = Some(Src { kind, name });
    }
    /// Writes a 64-bit little-endian value at byte offset `off` (two words, same source).
    pub fn set64(&mut self, off: usize, v: u64, kind: Kind, name: &'static str) {
        self.set(off, v as u32, kind, name);
        self.set(off + 4, (v >> 32) as u32, kind, name);
    }
    /// Writes an `UNKNOWN_*` constant at its offset.
    pub fn unknown(&mut self, u: Unknown) {
        self.set(u.off, u.value, Kind::Unknown, u.name);
    }
    pub fn unknowns(&mut self, us: &[Unknown]) {
        for &u in us {
            self.unknown(u);
        }
    }
    pub fn get(&self, off: usize) -> u32 {
        self.words[off / 4]
    }
    pub fn bytes(&self) -> Vec<u8> {
        self.words.iter().flat_map(|w| w.to_le_bytes()).collect()
    }
    pub fn coverage(&self) -> Coverage {
        let mut c = Coverage::default();
        for (w, s) in self.words.iter().zip(&self.src) {
            if *w == 0 {
                continue;
            }
            match s.map(|s| s.kind) {
                Some(Kind::Measured) => c.measured += 1,
                Some(Kind::Fit) => c.fit += 1,
                Some(Kind::Guess) => c.guess += 1,
                Some(Kind::Partial) => c.partial += 1,
                Some(Kind::Unknown) => c.unknown += 1,
                Some(Kind::Input) => c.input += 1,
                None => c.untagged += 1,
            }
        }
        c
    }
}

/// A block that lives in a buffer at GPU address `va`.
#[derive(Clone, Debug)]
pub struct Placed {
    pub va: u64,
    pub block: Block,
}

/// A change of some bits of one word inside the caller's data (e.g. a size field inside a USC instruction).
#[derive(Clone, Copy, Debug)]
pub struct BitPatch {
    pub va: u64,
    pub mask: u32,
    pub value: u32,
    pub src: Src,
}

/// Why a description cannot be built.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// Size 0 or past 4096.
    Size { width: u32, height: u32 },
    /// A value no capture measured for this target (`force` lifts this and uses the nearest measured one).
    Unmeasured(String),
    /// Exactly one draw is measured (one draw of 3N vertices for N triangles).
    Draws(usize),
    /// A draw's vertex count must be a positive multiple of 3 (triangle list).
    Vertices(u32),
    /// The caller's geometry context data has the wrong size.
    GeomInput(usize),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Size { width, height } => write!(f, "size {width}x{height}: must be 1..4096 on both axes"),
            Error::Unmeasured(what) => write!(f, "{what}: not measured by any capture; force to use the nearest measured value"),
            Error::Draws(n) => write!(f, "{n} draws: only one draw (of 3N vertices) is measured"),
            Error::Vertices(v) => write!(f, "vertex count {v}: must be a positive multiple of 3"),
            Error::GeomInput(n) => write!(f, "geometry context data has {n} words, expected {}", build::CTX_GEOM_BYTES / 4),
        }
    }
}

impl std::error::Error for Error {}
