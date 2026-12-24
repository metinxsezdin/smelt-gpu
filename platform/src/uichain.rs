//! iOS's blur chain by copies (`SMELT_UI_CHAIN=1`): a pass into level n of a texture that reads level n - 1 of the same one gets that level as a plain picture without levels.
//!
//! Without the switch such a pass gets the whole chain, placed as the vendor's texture unit reads it (`uimips`), and only the formats and sizes measured there. A single level needs no
//! layout: its rows are cut out of the runtime's copy. It is the first step towards a turn for the whole chain, where the level before is a picture of ours; here nothing is written into
//! iOS's image and no turn is taken, the picture is compared as any other.
//!
//! That holds only where the function reads exactly that level: no second one, no blend of two, no question about the size or the number of levels. The function is known by name and read
//! ([`FUNCTIONS`]); the level is in the draw's data and is checked for every draw ([`check`]). Everything else is refused by name.
//!
//! The function still asks for level n - 1 of a picture that has one level, and must get the last there is. That is the API's rule; nobody has measured it on this driver. A pass into
//! level 1 asks for level 0 and shows nothing of it: only one into level 2 or further does (SHARED-TARGETS.md, "The blur chain by copies").

use crate::pushbind::Stage;
use crate::uilive::No;
use crate::uipass::Draw;
use std::sync::Arc;

/// A function that reads one level of its texture and nothing else of it: its name, the texture's slot, and the buffer's whose first four bytes are the level, a float.
///
/// `variable_blur_downsample_frag_lph`: thirteen reads or fewer, all at that level, by a sampler of its own (nearest level; zero outside the picture). In all 5,708 recorded draws the level
/// is the target's less one. Not here, though of the same family: `variable_blur_frag_lph` asks for size and number of levels and blends two; the others read other textures.
const FUNCTIONS: [(&str, u32, u32); 1] = [("variable_blur_downsample_frag_lph", 3, 1)];

/// `SMELT_UI_CHAIN=1`.
#[cfg(not(test))]
pub fn wanted() -> bool {
    static W: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *W.get_or_init(|| std::env::var("SMELT_UI_CHAIN").is_ok_and(|v| v == "1"))
}

#[cfg(test)]
thread_local!(pub(crate) static ON: std::cell::Cell<bool> = const { std::cell::Cell::new(false) });
#[cfg(test)]
pub fn wanted() -> bool { ON.get() }

/// The one level a pass reads of its own texture: which of the pass's textures that is, and the level.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct One {
    pub texture: usize,
    pub level: u32,
}

fn no<T>(class: String, detail: String) -> Result<T, No> { Err(No(class, detail)) }

/// The function a draw of `function` is known by, if it reads `texture` and that is right.
fn known(d: &Draw, function: &str, texture: usize) -> Result<Option<u32>, No> {
    let slots: Vec<_> = d.textures.iter().filter(|t| *t.1 == texture).map(|t| *t.0).collect();
    if slots.is_empty() { return Ok(None) }
    let Some(f) = FUNCTIONS.iter().find(|f| f.0 == function) else { return no(format!("ui-chain-function:{function}"), "reads its target's texture, and nobody showed that it reads one level".into()) };
    if slots != [(Stage::Fragment, f.1)] { return no("ui-chain-slot".into(), format!("{function} reads its target's texture at {slots:?}")) }
    Ok(Some(f.2))
}

/// For a pass into `level` (1 or more) whose own texture is its `texture`; `function` names a pipeline's fragment function.
pub fn one<'a>(level: u32, texture: usize, draws: &[Draw], function: impl Fn(usize) -> &'a str) -> Result<One, No> {
    for d in draws { known(d, function(d.pipe), texture)?; }
    let Some(level) = level.checked_sub(1) else { return no("ui-chain-level".into(), "a pass into level 0 reads its own texture".into()) };
    Ok(One { texture, level })
}

/// Every draw that reads the pass's own texture reads that level: by the data as the GPU read it, `buffers`.
pub fn check<'a>(one: One, draws: &[Draw], function: impl Fn(usize) -> &'a str, buffers: &[Arc<Vec<u8>>]) -> Result<(), No> {
    for (i, d) in draws.iter().enumerate() {
        let Some(slot) = known(d, function(d.pipe), one.texture)? else { continue };
        let level = d.buffers.get(&(Stage::Fragment, slot)).and_then(|b| buffers.get(b.buffer)?.get(b.offset as usize..)?.first_chunk::<4>()).map(|b| f32::from_le_bytes(*b));
        if level != Some(one.level as f32) { return no("ui-chain-level".into(), format!("draw {i} reads level {level:?} of its target's texture, not {}", one.level)) }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::uipass::Bind;
    use smelt_cmd::{draws::Rect, multi::Topology};
    use std::collections::BTreeMap;

    const NAME: &str = FUNCTIONS[0].0;

    fn draw(pipe: usize, texture: usize, offset: u64) -> Draw {
        Draw { pipe, buffers: BTreeMap::from([((Stage::Fragment, 1), Bind { buffer: 0, offset })]), textures: BTreeMap::from([((Stage::Fragment, 3), texture)]), samplers: BTreeMap::new(),
            topology: Topology::Strip, index: None, count: 4, instances: 1, first: 0, base_vertex: 0, scissor: Rect { x: 0, y: 0, w: 8, h: 8 }, viewport: (8, 8) }
    }

    /// The level is the target's less one in every draw that reads the target's texture, to the bit; any other function, slot or level has its own name, and other textures are free.
    #[test]
    fn only_the_level_before_and_only_by_a_function_that_was_read() {
        let class = |r: Result<One, No>| r.map_err(|n| n.0);
        let of = |p: usize| [NAME, "variable_blur_frag_lph", "filter_blur_fragment"][p];
        assert_eq!(class(one(2, 0, &[draw(0, 0, 0)], of)), Ok(One { texture: 0, level: 1 }));
        assert_eq!(class(one(0, 0, &[draw(0, 0, 0)], of)), Err("ui-chain-level".into()));
        for (p, name) in [(1, "ui-chain-function:variable_blur_frag_lph"), (2, "ui-chain-function:filter_blur_fragment")] {
            assert_eq!(class(one(2, 0, &[draw(0, 0, 0), draw(p, 0, 0)], of)), Err(name.into()));
            assert!(one(2, 0, &[draw(0, 0, 0), draw(p, 1, 0)], of).is_ok(), "another texture");
        }
        let mut twice = draw(0, 0, 0);
        twice.textures.insert((Stage::Fragment, 4), 0);
        assert_eq!(class(one(2, 0, &[twice], of)), Err("ui-chain-slot".into()));

        let bytes = |l: &[f32]| vec![Arc::new(l.iter().flat_map(|x| x.to_le_bytes()).collect::<Vec<u8>>())];
        let ok = |d: &[Draw], b: &[Arc<Vec<u8>>]| check(One { texture: 0, level: 1 }, d, of, b).map_err(|n| n.0);
        assert_eq!(ok(&[draw(0, 0, 0), draw(0, 0, 8)], &bytes(&[1.0, 9.0, 1.0])), Ok(()));
        for wrong in [0.0, 2.0, 0.5, 1.0 + f32::EPSILON, -1.0, f32::NAN] {
            assert_eq!(ok(&[draw(0, 0, 0), draw(0, 0, 8)], &bytes(&[1.0, 9.0, wrong])), Err("ui-chain-level".into()), "{wrong}");
        }
        assert_eq!(ok(&[draw(0, 0, 12)], &bytes(&[1.0, 1.0, 1.0])), Err("ui-chain-level".into()), "past the buffer");
        assert_eq!(ok(&[draw(0, 1, 0)], &bytes(&[7.0])), Ok(()), "another texture");
    }
}
