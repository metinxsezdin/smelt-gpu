//! The plan of a whole row in one turn (SHARED-TARGETS.md, 18, step 1): which buffer of ours each pass draws into, what it finds there, what it reads from which buffer, and whom it waits for. No GPU and no
//! memory: `uilive::row` asks it, `uishared::row` draws by it, and `ui_census --whole` counts with it.
//!
//! Every picture the row draws (one level of one texture) has one buffer for the whole row, the screen like any other: nothing of iOS's is touched before the row's word. A pass that loads a picture draws on
//! in its buffer; what the row did not draw was copied there ahead.
//!
//! **Who waits for whom** (the rule of aee277e35403c93ec's `uilive/picture.rs`, but for what a buffer of ours makes needless): a pass waits for those that drew what it reads, for the last that drew its own
//! picture, and for those that read *its buffer* since. Who read Vulkan's memory is not disturbed by a pass that draws into ours. A reader of several levels gets them from the CPU, in the vendor's layout, so
//! it begins a new group: the CPU waits for all before it, and nobody after it waits for them any more.

use std::collections::{BTreeMap, BTreeSet};

use reims_vgpu_vulkan::offload::PassRecord;
use smelt_cmd::multi::Topology;

use crate::uilive::{No, Plan};
use crate::uimips::{self, extent};
use crate::uipass::{BGRA8, RGBA16F, TARGET};

/// A pass as iDroid names it within its row.
pub struct Asked<'a> {
    pub rec: &'a PassRecord,
    pub plan: &'a Plan,
    /// Its picture lies in memory that Smelt could map, as the screen does.
    pub shared: bool,
    /// The last pass of the row before it that drew the same picture.
    pub before: Option<usize>,
    /// Of its textures, by index into [`Plan::textures`], those of which the row drew a level: by level, the last pass that did.
    pub drawn: BTreeMap<usize, Vec<Option<usize>>>,
    /// Of a pass that neither loads nor clears: an equal copy of just these draws had every pixel written.
    pub covered: bool,
}

/// What a row may hold, step by step. Everything else is refused by name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Takes {
    pub loads: bool,
    pub screen: bool,
    pub formats: bool,
    pub levels: bool,
}

impl Takes {
    pub const ALL: Takes = Takes { loads: true, screen: true, formats: true, levels: true };
}

/// What a pass finds in its buffer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Begin {
    /// Nothing it looks at: it clears, to zero where its picture's contents were undefined.
    Clear,
    /// What an earlier pass of the row left there.
    On,
    /// What the picture held before the row, copied there ahead.
    Ahead,
}

/// Where a texture that the row drew is read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Read {
    /// One level: this buffer, as a plain picture.
    Picture(usize),
    /// Several: each level's buffer. None: the row did not draw it, and it comes with the copy of the texture.
    Levels(Vec<Option<usize>>),
}

/// One picture of the row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Buffer {
    pub size: (u32, u32),
    pub format: u64,
    /// It has to hold the picture before the row begins.
    pub ahead: bool,
    /// The passes that draw it, in order. After the last it is what Vulkan's picture is compared with, or takes.
    pub passes: Vec<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Step {
    pub buffer: usize,
    pub begin: Begin,
    /// By index into [`Plan::textures`]. What is not named here comes from outside the row, as in a turn of one pass.
    pub reads: BTreeMap<usize, Read>,
    /// The passes of its group whose end the GPU waits for.
    pub after: Vec<usize>,
    /// The CPU waits for all of a group before it makes the next one's jobs.
    pub group: usize,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Row {
    pub buffers: Vec<Buffer>,
    pub steps: Vec<Step>,
}

fn no<T>(class: &str, k: usize, why: impl std::fmt::Display) -> Result<T, No> { Err(No(class.into(), format!("pass {k} {why}"))) }

/// The number of the shared memory a pass draws, if its picture lies in such.
fn shared_target(a: &Asked) -> Option<u64> {
    let c = a.rec.colors.iter().find(|c| c.index == 0)?;
    a.rec.textures.get(&c.texture)?.shared.as_ref().filter(|_| a.shared).map(|s| s.id)
}

/// Whether a pass can be in a row at all, whatever the others are.
fn fits(k: usize, a: &Asked, takes: Takes) -> Result<(), No> {
    let p = a.plan;
    if p.depth.is_some() || p.astc || p.ten || p.draws.is_empty() || p.draws.iter().any(|d| matches!(d.topology, Topology::Lines | Topology::Points)) {
        return no("row-pass", k, format!("is of a kind that has no turn yet: {}", p.shape));
    }
    if let Some((w, h)) = p.part { return no("row-part", k, format!("renders {w}x{h} of its target")) }
    if ![BGRA8, RGBA16F].contains(&p.format) { return no("row-format", k, format!("draws into MTLPixelFormat {}", p.format)) }
    if p.width > TARGET.0 || p.height > TARGET.1 { return no("row-size", k, format!("draws {}x{}, at most {}x{}", p.width, p.height, TARGET.0, TARGET.1)) }
    if p.undefined && !a.covered { return no("row-undefined", k, "neither loads nor clears colour 0, and no equal copy shows every pixel written") }
    if p.load && !takes.loads { return no("row-load", k, "loads its picture") }
    if a.shared && !takes.screen { return no("row-screen", k, "draws a shared picture") }
    // iDroid lets the screen land in BGRA8 alone.
    if a.shared && p.format != BGRA8 { return no("row-screen", k, format!("draws a shared picture of MTLPixelFormat {}", p.format)) }
    Ok(())
}

/// The plan of a row, or why the whole row is Vulkan's.
pub fn row(passes: &[Asked], takes: Takes) -> Result<Row, No> {
    let mut out = Row::default();
    // By buffer: who read it since it was last drawn.
    let mut readers: Vec<BTreeSet<usize>> = vec![];
    if passes.len() < 2 { return Err(No("row-short".into(), format!("{} passes", passes.len()))) }
    for (k, a) in passes.iter().enumerate() {
        fits(k, a, takes)?;
        let p = a.plan;
        if p.format != passes[0].plan.format && !takes.formats { return no("row-format", k, "draws into another format than the first") }
        // The buffer that pass `j` drew last, as the row says. One that another drew since is not what is meant.
        let of = |j: usize| match out.steps.get(j).map(|s| s.buffer) {
            Some(b) if out.buffers[b].passes.last() == Some(&j) => Ok(b),
            _ => no("row-order", k, format!("is said to come after pass {j}, which does not stand before it or did not draw there last")),
        };
        // Vulkan has drawn nothing of the row while we do, so the memory of a shared picture is as it was before: right for who reads it before the row draws it, and wrong for who reads it later by a texture
        // iDroid does not name, as one surface has several.
        let memory = |id: &u64| a.rec.textures.get(id).and_then(|t| t.shared.as_ref()).map(|s| s.id);
        for (j, b) in passes[..k].iter().enumerate().filter_map(|(j, b)| Some((j, shared_target(b)?))) {
            if let Some(i) = (0..p.textures.len()).find(|i| !a.drawn.contains_key(i) && memory(&p.textures[*i].0) == Some(b)) { return no("row-alias", k, format!("reads by texture {i} the memory of the picture that pass {j} drew, and is not said to")) }
            if a.before.is_none() && shared_target(a) == Some(b) { return no("row-alias", k, format!("draws into the memory of the picture that pass {j} drew, and is not said to")) }
        }
        let own = a.before.map(of).transpose()?;
        if let Some(b) = own {
            let was = &out.buffers[b];
            if (was.size, was.format) != ((p.width, p.height), p.format) { return no("row-view", k, format!("draws a picture of {:?}, format {}, as {}x{}, format {}", was.size, was.format, p.width, p.height, p.format)) }
            // Its first contents would be gone behind the row, and nobody could compare them.
            if !p.load { return no("row-again", k, "clears a picture the row drew") }
        }
        let mut reads = BTreeMap::new();
        for (&i, drawn) in &a.drawn {
            let Some(t) = p.textures.get(i).and_then(|t| a.rec.textures.get(&t.0)) else { return no("row-order", k, format!("has no texture {i}")) };
            let at = |level: u32| -> Result<Option<usize>, No> {
                let Some(j) = drawn.get(level as usize).copied().flatten() else { return Ok(None) };
                let b = of(j)?;
                let (was, size) = (&out.buffers[b], (extent(t.width as u32, level), extent(t.height as u32, level)));
                if (was.size, was.format) != (size, t.pixel_format) { return no("row-view", k, format!("reads a picture of {:?}, format {}, as {size:?}, format {}", was.size, was.format, t.pixel_format)) }
                if own == Some(b) { return no("row-loop", k, "reads the picture it draws") }
                Ok(Some(b))
            };
            let levels = p.levels.get(i).copied().unwrap_or(1);
            let read = match p.one.filter(|o| o.texture == i) {
                Some(one) => match at(one.level)? { Some(b) => Read::Picture(b), None => return no("row-level", k, format!("reads level {} of its texture, which no pass before it drew", one.level)) },
                None if levels < 2 => match at(0)? { Some(b) => Read::Picture(b), None => continue },
                None => {
                    let all = (0..levels).map(at).collect::<Result<Vec<_>, _>>()?;
                    if all.iter().all(Option::is_none) { continue }
                    if !takes.levels { return no("row-levels", k, "may read several levels that the row drew") }
                    if let Some(why) = uimips::refusal(t.pixel_format as u32, t.width as u32, t.height as u32, levels) { return no("row-levels", k, why) }
                    Read::Levels(all)
                }
            };
            reads.insert(i, read);
        }
        if let Some(one) = p.one && !reads.contains_key(&one.texture) { return no("row-level", k, format!("reads level {} of its texture, and nobody is named who drew it", one.level)) }

        let last = |b: usize| *out.buffers[b].passes.last().expect("a buffer has a pass");
        let mut group = out.steps.last().map_or(0, |s| s.group);
        let placed = |r: &Read| if let Read::Levels(all) = r { all.iter().flatten().any(|&b| out.steps[last(b)].group == group) } else { false };
        if reads.values().any(placed) { group += 1 }
        let mut after: BTreeSet<usize> = reads.values().filter_map(|r| if let Read::Picture(b) = r { Some(last(*b)) } else { None }).collect();
        if let Some(b) = own { after.insert(last(b)); after.extend(&readers[b]) }
        after.retain(|&j| out.steps[j].group == group);

        let begin = match (p.load, own) { (true, Some(_)) => Begin::On, (true, None) => Begin::Ahead, _ => Begin::Clear };
        let buffer = own.unwrap_or_else(|| {
            out.buffers.push(Buffer { size: (p.width, p.height), format: p.format, ahead: begin == Begin::Ahead, passes: vec![] });
            readers.push(BTreeSet::new());
            out.buffers.len() - 1
        });
        for r in reads.values() { if let Read::Picture(b) = r { readers[*b].insert(k); } }
        out.buffers[buffer].passes.push(k);
        readers[buffer].clear();
        out.steps.push(Step { buffer, begin, reads, after: after.into_iter().collect(), group });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::uichain::One;
    use crate::uilive::tests::{record, sampled, texture};
    use crate::uilive::{plan, tests::fixed};

    const CLEAR: u64 = 2;
    const LOAD: u64 = 1;


    /// A pass made up for a row: what it does with its picture, and of the one texture it reads who drew which level.
    #[derive(Clone)]
    struct Made { rec: PassRecord, plan: Plan, shared: bool, before: Option<usize>, drawn: BTreeMap<usize, Vec<Option<usize>>>, covered: bool }

    impl Made {
        fn ask(&self) -> Asked<'_> { Asked { rec: &self.rec, plan: &self.plan, shared: self.shared, before: self.before, drawn: self.drawn.clone(), covered: self.covered } }
        /// It reads `texture` of this size and format, with `levels` that its samplers may read.
        fn reads(mut self, (format, w, h): (u64, u64, u64), levels: u32, drawn: &[Option<usize>]) -> Made {
            let i = self.at();
            let id = self.plan.textures[i].0;
            self.rec.textures.insert(id, texture(format, w, h));
            self.plan.levels[i] = levels;
            self.drawn.insert(i, drawn.to_vec());
            self
        }
        fn at(&self) -> usize { self.plan.textures.iter().position(|t| t.0 == 3).expect("the texture it samples") }
        fn before(mut self, j: usize) -> Made { self.before = Some(j); self }
    }

    fn row_of(passes: &[Made], takes: Takes) -> Result<Row, No> { row(&passes.iter().map(Made::ask).collect::<Vec<_>>(), takes) }
    fn class(r: Result<Row, No>) -> String { r.map_or_else(|n| n.0, |r| format!("{r:?}")) }
    fn afters(r: &Row) -> Vec<Vec<usize>> { r.steps.iter().map(|s| s.after.clone()).collect() }

    /// `load`: as Metal has it.
    fn maker() -> Option<impl Fn(u64, u64, u64, u64) -> Made> {
        let (p, _) = fixed()?;
        Some(move |format: u64, w: u64, h: u64, load: u64| {
            let mut pipeline = (*p).clone();
            pipeline.colors[0].1 = format;
            let mut rec = record(&std::sync::Arc::new(pipeline), w, h, vec![]);
            rec.textures.insert(1, texture(format, w, h));
            rec.colors[0].load = load;
            let plan = plan(&rec, sampled).unwrap_or_else(|e| panic!("{}: {}", e.0, e.1));
            Made { rec, plan, shared: false, before: None, drawn: BTreeMap::new(), covered: false }
        })
    }

    /// The screen drawn, a blur that reads it, the screen drawn on (aee277e35403c93ec's case): the third waits for the second, which reads its buffer, and not only for the first. A pass that read the
    /// same picture out of Vulkan's memory before the row drew it holds up nobody.
    #[test]
    fn who_draws_on_waits_for_those_that_read_the_buffer() {
        let Some(m) = maker() else { return println!("SKIP: no grabs") };
        let screen = (BGRA8, 780, 1740);
        let row = |first: Made| row_of(&[first, m(BGRA8, 126, 126, CLEAR).reads(screen, 1, &[Some(0)]), m(BGRA8, 780, 1740, LOAD).before(0), m(BGRA8, 164, 164, CLEAR).reads(screen, 1, &[Some(2)])], Takes::ALL).unwrap();
        let r = row(m(BGRA8, 780, 1740, LOAD));
        assert_eq!(afters(&r), [vec![], vec![0], vec![0, 1], vec![2]]);
        assert_eq!(r.steps.iter().map(|s| (s.buffer, s.begin)).collect::<Vec<_>>(), [(0, Begin::Ahead), (1, Begin::Clear), (0, Begin::On), (2, Begin::Clear)]);
        assert_eq!(r.buffers.iter().map(|b| (b.ahead, b.passes.clone())).collect::<Vec<_>>(), [(true, vec![0, 2]), (false, vec![1]), (false, vec![3])]);
        // Cleared by the row, it needs no copy ahead.
        assert!(!row(m(BGRA8, 780, 1740, CLEAR)).buffers[0].ahead);
        // The first reads the screen as it was before the row: nobody drew that, so nothing is said of it, and who draws the screen next does not wait.
        let r = row_of(&[m(BGRA8, 126, 126, CLEAR).reads(screen, 1, &[None]), m(BGRA8, 780, 1740, LOAD)], Takes::ALL).unwrap();
        assert!(afters(&r).iter().all(Vec::is_empty) && r.steps[0].reads.is_empty());
    }

    /// Home's small chain, each level out of the one before; then a pass that may read all of them: the CPU places the levels, so a group begins, and nobody in it waits for the one before.
    #[test]
    fn a_reader_of_several_levels_begins_a_group() {
        let Some(m) = maker() else { return println!("SKIP: no grabs") };
        let (w, h) = (68u64, 72u64);
        let chain = |n: u32| {
            let mut x = m(BGRA8, w >> n, h >> n, CLEAR);
            if n > 0 {
                let i = x.at();
                x = x.reads((BGRA8, w, h), 4, &(0..4).map(|l| (l < n as usize).then_some(l)).collect::<Vec<_>>());
                x.plan.one = Some(One { texture: i, level: n - 1 });
            }
            x
        };
        let mut row: Vec<Made> = (0..4).map(chain).collect();
        let r = row_of(&row, Takes { levels: false, ..Takes::ALL }).unwrap();
        assert_eq!(afters(&r), [vec![], vec![0], vec![1], vec![2]]);
        assert!(r.steps.iter().all(|s| s.group == 0));
        row.push(m(BGRA8, 780, 1740, LOAD).reads((BGRA8, w, h), 4, &[Some(0), Some(1), Some(2), Some(3)]));
        row.push(m(BGRA8, 126, 126, CLEAR).reads((BGRA8, 780, 1740), 1, &[Some(4)]));
        assert_eq!(class(row_of(&row, Takes { levels: false, ..Takes::ALL })), "row-levels");
        let r = row_of(&row, Takes::ALL).unwrap();
        assert_eq!(r.steps[4].reads.values().next(), Some(&Read::Levels(vec![Some(0), Some(1), Some(2), Some(3)])));
        assert_eq!(r.steps[4..].iter().map(|s| (s.group, s.after.clone())).collect::<Vec<_>>(), [(1, vec![]), (1, vec![4])]);
        // A sampler that reads level 0 alone needs none of it.
        row[4] = m(BGRA8, 780, 1740, LOAD).reads((BGRA8, w, h), 1, &[Some(0), Some(1), Some(2), Some(3)]);
        let r = row_of(&row, Takes { levels: false, ..Takes::ALL }).unwrap();
        assert_eq!((r.steps[4].group, r.steps[4].after.clone()), (0, vec![0]));
        // The level before was drawn by nobody of the row.
        row[1].drawn.values_mut().for_each(|l| l[0] = None);
        assert_eq!(class(row_of(&row, Takes::ALL)), "row-level");
        row[1].drawn.clear();
        assert_eq!(class(row_of(&row, Takes::ALL)), "row-level");
    }

    /// The screen's memory by another texture: read before the row drew it, it is what it was; read or drawn after, and iDroid does not say so, the row is refused. Said, it is the row's picture.
    #[test]
    fn the_screen_is_known_by_its_memory() {
        let Some(m) = maker() else { return println!("SKIP: no grabs") };
        let (w, h) = (780u64, 1740u64);
        let memory = |id: u64| crate::uishared::tests::picture(id, id as i32, 44, w as u32, h as u32, w as u32, 4);
        let screen = |load: u64| { let mut x = m(BGRA8, w, h, load); x.shared = true; x.rec.textures.get_mut(&1).unwrap().shared = Some(memory(7)); x };
        let reader = |id: u64, drawn: &[Option<usize>]| { let mut x = m(BGRA8, 126, 126, CLEAR); if !drawn.is_empty() { x = x.reads((BGRA8, w, h), 1, drawn) } else { x.rec.textures.insert(3, texture(BGRA8, w, h)); } x.rec.textures.get_mut(&3).unwrap().shared = Some(memory(id)); x };
        let of = |row: &[Made]| row_of(row, Takes::ALL);
        let r = of(&[reader(7, &[]), screen(LOAD), reader(8, &[]), reader(7, &[Some(1)])]).unwrap();
        assert_eq!((afters(&r), r.steps[0].reads.is_empty(), r.steps[2].reads.is_empty(), r.steps[3].reads.is_empty()), (vec![vec![], vec![], vec![], vec![1]], true, true, false));
        assert!(r.buffers[1].ahead);
        assert_eq!(class(of(&[screen(CLEAR), reader(7, &[])])), "row-alias");
        assert_eq!(class(of(&[screen(CLEAR), reader(8, &[]), screen(LOAD)])), "row-alias");
        assert!(of(&[screen(CLEAR), reader(8, &[]), screen(LOAD).before(0)]).is_ok());
        let mut half = m(RGBA16F, 98, 98, CLEAR);
        half.shared = true;
        assert_eq!(class(of(&[screen(CLEAR), half])), "row-screen");
    }

    /// Each step's kind is refused by name while the step is off, and what no step takes always.
    #[test]
    fn what_a_row_does_not_hold_is_named() {
        let Some(m) = maker() else { return println!("SKIP: no grabs") };
        let small = || m(BGRA8, 126, 126, CLEAR);
        let with = |x: Made, takes: Takes| class(row_of(&[small(), x], takes));
        let good = |s: String| s.starts_with("Row {");
        let screen = || { let mut x = m(BGRA8, 780, 1740, CLEAR); x.shared = true; x };
        for (off, x, name) in [(Takes { loads: false, ..Takes::ALL }, m(BGRA8, 98, 98, LOAD), "row-load"), (Takes { screen: false, ..Takes::ALL }, screen(), "row-screen"),
            (Takes { formats: false, ..Takes::ALL }, m(RGBA16F, 98, 98, CLEAR), "row-format")] {
            assert_eq!(with(x.clone(), off), name);
            assert!(good(with(x, Takes::ALL)), "{name}");
        }
        let mut x = m(BGRA8, 126, 126, 0);
        assert!(x.plan.undefined);
        assert_eq!(with(x.clone(), Takes::ALL), "row-undefined");
        x.covered = true;
        assert!(good(with(x, Takes::ALL)));
        let spoiled = |f: &dyn Fn(&mut Made)| { let mut x = small(); f(&mut x); with(x, Takes::ALL) };
        assert_eq!(spoiled(&|x| x.plan.astc = true), "row-pass");
        assert_eq!(spoiled(&|x| x.plan.draws.clear()), "row-pass");
        assert_eq!(spoiled(&|x| x.plan.part = Some((12, 10))), "row-part");
        assert_eq!(spoiled(&|x| x.plan.format = 554), "row-format");
        assert_eq!(spoiled(&|x| x.plan.width = 781), "row-size");
        assert_eq!(class(row_of(&[small()], Takes::ALL)), "row-short");
        // What the row says of itself does not hold together.
        let of = |x: Made| with(x, Takes::ALL);
        assert_eq!(of(small().before(0)), "row-again");
        assert_eq!(of(m(BGRA8, 98, 98, LOAD).before(0)), "row-view");
        assert_eq!(of(m(BGRA8, 126, 126, LOAD).before(1)), "row-order");
        assert_eq!(of(small().reads((BGRA8, 126, 126), 1, &[Some(5)])), "row-order");
        assert_eq!(of(small().reads((BGRA8, 98, 98), 1, &[Some(0)])), "row-view");
        assert_eq!(of(small().reads((RGBA16F, 126, 126), 1, &[Some(0)])), "row-view");
        assert_eq!(of(m(BGRA8, 126, 126, LOAD).before(0).reads((BGRA8, 126, 126), 1, &[Some(0)])), "row-loop");
        // Pass 0's picture was drawn on by pass 1: who is said to read pass 0's reads another picture than it means.
        assert_eq!(class(row_of(&[small(), m(BGRA8, 126, 126, LOAD).before(0), m(BGRA8, 98, 98, CLEAR).reads((BGRA8, 126, 126), 1, &[Some(0)])], Takes::ALL)), "row-order");
    }
}
