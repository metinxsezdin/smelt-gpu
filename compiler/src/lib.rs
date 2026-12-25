//! Smelt shader compiler, first half: AIR -> our IR -> scalar, folded, register-allocated IR.
//! The AIR reader is metal2vulkan-air (path dependency, see Cargo.toml and README).

pub mod backend;
pub mod fixedfrag;
pub mod interp;
pub mod ir;
pub mod inplacefrag;
pub mod isel;
pub mod lower;
pub mod matrixfrag;
pub mod pair;
pub mod passes;
pub mod blurfrag;
pub mod lumafrag;
pub mod rimfrag;
pub mod edrfrag;
pub mod captured;
pub mod dither;
pub mod pathfrag;
pub mod regalloc;
pub mod sample;
pub mod tileread_f32;
pub mod varying;
pub mod vertex;
pub mod vgen;

#[derive(Clone, Debug, PartialEq)]
pub enum Error {
    /// metal2vulkan-air refused the input.
    Air(String),
    /// A valid AIR construct this compiler does not handle yet; names the construct.
    Unsupported(String),
    Invalid(String),
    Interp(String),
    OutOfRegisters(String),
    /// No confirmed encoding.
    Encode(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}

impl std::error::Error for Error {}

/// AIR bytes -> optimised scalar IR.
pub fn compile(bytes: &[u8], entry: &str) -> Result<ir::Func, Error> {
    passes::optimise(&lower::lower_bytes(bytes, entry)?)
}
