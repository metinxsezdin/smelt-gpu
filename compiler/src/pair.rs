//! One entry point for a vertex + fragment pair (the census and the platform layer use this, not the parts):
//! link (`vertex::drop_dead_varyings` with the varying keys the fragment reads), then the vertex program
//! (`vertex::select_vertex`) and the fragment side: the per-pixel varying program (`varying::select_pixel`) when the
//! fragment reads varyings, else the plain fragment program (`isel::select_fragment_prog`).
use crate::ir::{Func, Input, Op, Stage};
use crate::isel::{self, FragProgram, FragTarget};
use crate::varying::{self, PixelProgram};
use crate::vertex::{self, Layout, VertexProgram};
use crate::Error;

/// The fragment side of a pair.
#[derive(Debug)]
pub enum Fragment {
    /// Reads varyings: per-pixel program, its iterator state and uniform DMA.
    Pixel(PixelProgram),
    /// Reads no varyings.
    Plain(FragProgram),
}

#[derive(Debug)]
pub struct Pair {
    /// Varying keys the fragment reads (the link's live set), in instruction order, deduplicated.
    pub live: Vec<String>,
    /// Vertex outputs before the link (all varyings + position words).
    pub outputs_unlinked: Option<u8>,
    /// The linked vertex program: words, `outputs` (VDM header count), `fetch`, `shared_dmas`, `buffer_records`, literals.
    pub vertex: VertexProgram,
    pub fragment: Fragment,
}

/// Varying keys a fragment function reads.
pub fn live_varyings(frag: &Func) -> Vec<String> {
    let mut live: Vec<String> = vec![];
    for i in &frag.insts {
        if let Op::Input {
            input: Input::Varying { key, .. },
            ..
        } = &i.op
        {
            if !live.contains(key) {
                live.push(key.clone());
            }
        }
    }
    live
}

/// Compile an optimised scalar vertex + fragment pair. `target` is used only for a fragment without varyings.
pub fn compile_pair(
    vert: &Func,
    frag: &Func,
    layout: &Layout,
    target: FragTarget,
) -> Result<Pair, Error> {
    if vert.stage != Stage::Vertex || frag.stage != Stage::Fragment {
        return Err(Error::Invalid(
            "compile_pair needs a vertex and a fragment function".into(),
        ));
    }
    let live = live_varyings(frag);
    let outputs_unlinked = vertex::select_vertex(vert, layout).ok().map(|p| p.outputs);
    let linked = vertex::drop_dead_varyings(vert, &live);
    let vertex = vertex::select_vertex(&linked, layout)?;
    let fragment = if live.is_empty() {
        Fragment::Plain(isel::select_fragment_prog(frag, target)?)
    } else {
        Fragment::Pixel(varying::select_pixel(frag)?)
    };
    Ok(Pair {
        live,
        outputs_unlinked,
        vertex,
        fragment,
    })
}
