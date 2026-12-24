//! `SMELT_KICK`: one thing of a render's surroundings changed, to learn what a dropped pass ran out of (UI-PASSES-PLAN, "Dropped passes"). For
//! `pvrexec::render`, the path of `ui_replay`: single jobs with iOS off. Without it every number is the vendor's, as in all runs before.
//!
//! Words, by commas; anything else is an error, and nothing is sent:
//! - `spill`: a spill buffer the way the vendor makes it (capui2): 32 MiB backed on demand, handed to the kick, with the two bits of the 3D command
//!   that come with it and its image state. 780x1740 and 832x1792 with 16 bytes a pixel in the tile, iOS's three colours or two of RGBA16F.
//! - `tails`: the tail pointers of the data set that is used in the buffer behind the TA's, as the vendor has them at these sizes.
//! - `round8`: the render size in the TA and the 3D command rounded up to 8, 784x1744 for 780x1740, with the scales that follow it, as in 23 captures
//!   of the vendor's into a target like ours (pitch 3120): what is stored is cut by the target's image state, so nothing goes past it.
//! - `scissors`: the table of the pass's scissors as long as the vendor makes it for as many changes (capui5), not 16 entries always.
//! - `local=HEX:HEX`: the pass's own free list, pages at the start and at most (the vendor's: 4a:60). Its buffer has room for 0x400.
//! - `global=HEX`: the common free list's pages at the start (the vendor's: 200), of at most 0x10000.

use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Change {
    pub spill: bool,
    pub tails: bool,
    pub round8: bool,
    pub scissors: bool,
    pub local: (u32, u32),
    pub global: u32,
}

const VENDORS: Change = Change { spill: false, tails: false, round8: false, scissors: false, local: (0x4a, 0x60), global: 0x200 };

impl Change {
    pub fn is_vendors(&self) -> bool {
        *self == VENDORS
    }
}

fn parse(v: &str) -> Result<Change, String> {
    let mut c = VENDORS;
    let hex = |x: &str| u32::from_str_radix(x.trim_start_matches("0x"), 16).map_err(|_| format!("SMELT_KICK: {x} is no hexadecimal number"));
    for w in v.split(',').map(str::trim).filter(|w| !w.is_empty()) {
        match w.split_once('=') {
            None if w == "spill" => c.spill = true,
            None if w == "tails" => c.tails = true,
            None if w == "round8" => c.round8 = true,
            None if w == "scissors" => c.scissors = true,
            Some(("local", x)) => {
                let (a, b) = x.split_once(':').ok_or("SMELT_KICK: local=START:MOST")?;
                c.local = (hex(a)?, hex(b)?);
                // The vendor's buffer of 0x41000 bytes holds 0x10000 pages: 4 bytes a page and a page more.
                if c.local.0 == 0 || c.local.0 > c.local.1 || c.local.1 > 0x300 { return Err(format!("SMELT_KICK: local={x} does not fit its buffer")) }
            }
            Some(("global", x)) => {
                c.global = hex(x)?;
                // The kernel: growth of 0x100 pages must fit between the start and the most.
                if !(0x200..=0x8000).contains(&c.global) { return Err(format!("SMELT_KICK: global={x} is not between 200 and 8000")) }
            }
            _ => return Err(format!("SMELT_KICK: {w} is unknown")),
        }
    }
    Ok(c)
}

pub fn get() -> Result<Change, String> {
    static C: OnceLock<Result<Change, String>> = OnceLock::new();
    C.get_or_init(|| std::env::var("SMELT_KICK").map_or(Ok(VENDORS), |v| parse(&v))).clone()
}

/// The table of a pass's scissors, in memory only the GPU sees: TA +0x48 and 3D +0x98.
pub const SCISSORS_AT: u64 = 0x80_0011_f080;
/// The most changes in one pass of the vendor's (capui5's s_130, w_130, at 780x1740).
pub const SCISSORS_MOST: u64 = 130;

/// Where the table of `n` changes ends, TA +0x50 and 3D +0xa0, +0xa8: 8 bytes a change, room for 16 at a time. Right for all 12 passes of capui5
/// (1, 2, 16, 17, 18, 19, 40 and 130 changes) and all 28 of capui6 (four sizes, two formats, up to 65; viewports up to 33). With the end where 16 of them stop, the GPU dropped every pass of 18 but one: the fence comes, no pixel is
/// touched. With this end those passes draw, all3's real one as Vulkan does (2026-12-23, `$PVRSP/hybrid/dropped/scis`).
pub fn scissors_end(n: u64) -> Result<u64, String> {
    if n == 0 || n > SCISSORS_MOST { return Err(format!("refused: ui-scissors: {n} changes of the scissor in one pass (1 to {SCISSORS_MOST})")) }
    Ok(SCISSORS_AT + 0x80 * n.div_ceil(16))
}

/// The draws of a job that name a scissor or a viewport: `0900_0000 x y 2, 0a00_0000`, at the first draw `.. 0800_0000 3 0a00_0000`. Only the words that
/// the TA's record says are the stream: behind them may lie those of a longer job before (`uipool`).
pub fn changes(s: &smelt_cmd::snap::Snapshot) -> Result<u64, String> {
    let ta = s.parts.get("TA").filter(|t| t.len() > 7).ok_or("refused: ui-scissors: no TA command")?;
    changes_at(ta[6] as u64 | (ta[7] as u64) << 32, &|a, n| s.find(a, n).map(|(i, k)| s.bufs[i].words[k..k + n].to_vec()))
}

/// [`changes`] of the stream that the TA's record at `record` names, in a memory that `rd` reads.
fn changes_at(record: u64, rd: &dyn Fn(u64, usize) -> Option<Vec<u32>>) -> Result<u64, String> {
    const GEN: u64 = 0x80 << 32;
    let no = |what: &str| format!("refused: ui-scissors: {what}");
    let r = rd(record & 0xff_ffff_ffff, 4).ok_or_else(|| no("no TA record"))?;
    let count = rd((r[2] as u64 | (r[3] as u64 & 0xff) << 32) + 8, 1).ok_or_else(|| no("no count of the stream's chunks"))?[0] as usize;
    let chunks = Some(count).filter(|c| (1..=64).contains(c)).and_then(|c| rd(GEN + ((r[0] as u64) << 3), 2 * c)).ok_or_else(|| no("no table of the stream's chunks"))?;
    // The chunks behind each other, without what fills up the end of one: a draw's rectangles may go over it.
    let mut w = Vec::new();
    for (i, c) in chunks.chunks(2).enumerate() {
        w.extend(rd(0xeb_0000_2000 + 0x800 * i as u64, 2 * c[1] as usize).ok_or_else(|| no("a chunk of the stream is not in the job"))?);
    }
    Ok((4..w.len()).filter(|&k| w[k] == 0x0a00_0000 && (w[k - 4] == 0x0900_0000 || w[k - 2..k] == [0x0800_0000, 3])).count() as u64)
}

/// Why the GPU would drop a job whose table nobody lengthens (the screen's session): it names more scissors than its commands have room for, or how many
/// is not to be seen. `d3`: its 3D command; the TA command is built of `d`. A job without a stream draws nothing.
pub fn crowded(d: &smelt_cmd::Desc, d3: &[u32], rd: &dyn Fn(u64, usize) -> Option<Vec<u32>>) -> Option<String> {
    rd(0xeb_0000_2000, 1)?;
    let n = match changes_at(d.layout.state_record, rd) { Ok(n) => n, Err(e) => return Some(e) };
    let ends = [0xa0, 0xa8].map(|o| d3.get(o / 4..o / 4 + 2).map(|w| w[0] as u64 | (w[1] as u64) << 32));
    if ends != [Some(d.layout.geom_b); 2] { return Some(format!("refused: ui-scissors: the table ends at {:#x} in the TA command, at {ends:x?} in the 3D command", d.layout.geom_b)) }
    let room = d.layout.geom_b.saturating_sub(d.layout.geom_a) / 0x80 * 16;
    (n > room).then(|| format!("refused: ui-scissors: {n} changes of the scissor, a table for {room}"))
}

/// Where a job's table of scissors begins and ends. A pass without a draw has none, and its commands say 0 for both (capempty, 8 of 8, and
/// `$PVRSP/tri` `r05_clear`).
pub fn ends(s: &smelt_cmd::snap::Snapshot) -> Result<[u64; 2], String> {
    if s.find(0xeb_0000_2000, 2).is_some_and(|(i, k)| s.bufs[i].words[k + 1] == 0x0100_c020) { return Ok([0; 2]) }
    Ok([SCISSORS_AT, scissors_end(changes(s)?)?])
}

/// Ends a job's table of scissors where the vendor would, in its 3D command; the addresses are for `Layout::geom_a` and `geom_b`, of which the TA command
/// is built.
pub fn table(s: &mut smelt_cmd::snap::Snapshot) -> Result<[u64; 2], String> {
    let [from, end] = ends(s)?;
    let d3 = s.parts.get_mut("3D").filter(|w| w.len() > 0xac / 4).ok_or("refused: ui-scissors: no 3D command")?;
    if [d3[0x98 / 4], d3[0x9c / 4], d3[0xa4 / 4], d3[0xac / 4]] != [SCISSORS_AT as u32, 0x80, 0x80, 0x80] || d3[0xa0 / 4] != d3[0xa8 / 4] {
        return Err(format!("refused: ui-scissors: the 3D command names another table: {:08x?}", &d3[0x98 / 4..0xb0 / 4]));
    }
    if from == 0 {
        d3[0x98 / 4..0xb0 / 4].fill(0);
    } else {
        (d3[0xa0 / 4], d3[0xa8 / 4]) = (end as u32, end as u32);
    }
    Ok([from, end])
}

/// `scissors`: the end of the job's table in both commands. Returns the changes and the end.
pub fn scissors(snap: &smelt_cmd::snap::Snapshot, ta: &mut [u32], d3: &mut [u32]) -> Result<(u64, u64), String> {
    let n = changes(snap)?;
    let end = scissors_end(n)?;
    let at = |w: &[u32], o: usize| w[o / 4] as u64 | (w[o / 4 + 1] as u64) << 32;
    let old = at(ta, 0x50);
    if (at(ta, 0x48), at(d3, 0x98)) != (SCISSORS_AT, SCISSORS_AT) || at(d3, 0xa0) != old || at(d3, 0xa8) != old || old & 0xffff_ffff_ffff_f07f != 0x80_0011_f000 {
        return Err(format!("SMELT_KICK: scissors: the commands name {old:#x}, not a table of ours"));
    }
    (ta[0x50 / 4], d3[0xa0 / 4], d3[0xa8 / 4]) = (end as u32, end as u32, end as u32);
    Ok((n, end))
}

/// `round8`: TA +0x84 and the 3D command's words from +0x68 on, as the vendor has them for this size (capui2, capui4). The two must agree.
pub fn round8(w: u32, h: u32, ta: &mut [u32], d3: &mut [u32]) -> Result<(), String> {
    const SIZE: u32 = 1743 << 16 | 783;
    if (w, h) != (780, 1740) || ta[0x84 / 4] != 1739 << 16 | 779 || d3[0x68 / 4] != ta[0x84 / 4] || d3[0x6c / 4] != ta[0x84 / 4] {
        return Err(format!("SMELT_KICK: round8: {w}x{h} with {:08x} and {:08x}", ta[0x84 / 4], d3[0x68 / 4]));
    }
    ta[0x84 / 4] = SIZE;
    (d3[0x68 / 4], d3[0x6c / 4]) = (SIZE, SIZE);
    d3[0x74 / 4..0x8c / 4].copy_from_slice(&[0x39b3_2fd1, 0x3921_1a8d, 0x3b10_c90b, 0x3a82_2c89, 0x4605_ded6, 0x4694_e590]);
    Ok(())
}

/// pm4's image state of its own spill buffer, the second element of the images' array: its programs name it, and so do our jobs' (`uipass`).
#[cfg(feature = "hybrid")]
const STATE: u64 = 0xf0_4001_0020;

/// A spill buffer for a pass of iOS's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Spill {
    pub va: u64,
    pub size: u64,
    /// Its image state: address and words. The partial render's loading program reads the tiles back through it.
    pub state: (u64, [u32; 8]),
    /// The program that stores the tiles: address, its first words in the job, which name the vendor's place, and those that name ours.
    pub store: (u64, [u32; 4], [u32; 4]),
}

/// Where the spill buffer goes. The place our jobs' store program names (`uipass::spill_va`, the vendor's rule) is not free: 32 MiB from there on run
/// over the job's vertices and readback at 0x8003000000. Nothing of a job lies between those and its data at 0x8010000000.
#[cfg(feature = "hybrid")]
pub const PLACE: u64 = 0x80_0800_0000;
/// 3D +0x220: the job's kick hands a spill buffer over.
pub const HAS_SPILL: u32 = 0x0008_0000;

/// Only sizes and the pixel measured: capui2 `d_780x1740`, `d_832x1792`, `x_*`.
#[cfg(not(feature = "hybrid"))]
pub fn spill(w: u32, h: u32) -> Result<Spill, String> {
    Err(format!("SMELT_KICK: no spill buffer for {w}x{h} in this build"))
}

/// Only sizes and the pixel measured: capui2 `d_780x1740`, `d_832x1792`, `x_*`.
#[cfg(feature = "hybrid")]
pub fn spill(w: u32, h: u32) -> Result<Spill, String> {
    if (w, h) != crate::uipass::TARGET && (w, h) != crate::uipass::WIDE {
        return Err(format!("SMELT_KICK: no spill buffer for {w}x{h}"));
    }
    let va = PLACE;
    let store = |va: u64| -> Result<[u32; 4], String> {
        let b = smelt_cmd::passes::pr_program(&smelt_cmd::passes::ios_attachments(0), w, h, va).map_err(|e| format!("SMELT_KICK: the store program: {e:?}"))?;
        b.words.get(..4).and_then(|w| w.try_into().ok()).ok_or_else(|| "SMELT_KICK: no store program".into())
    };
    // Padded 1024x2048, 16 bytes a pixel.
    let state = [((w - 1) & 31) << 27 | 0x0018_0299, (w - 1) >> 5 | (h - 1) << 10, va as u32, 0x4000_0000 | (va >> 32) as u32, 0, 0, 0, 0];
    Ok(Spill { va, size: 1024 * 2048 * 16, state: (STATE, state), store: (smelt_cmd::fixed::U_SPM, store(crate::uipass::spill_va())?, store(va)?) })
}

/// Why a job must not go without a spill buffer: its commands say that there is one, at our place, where nobody but the UI session makes any. (A capture of the vendor's names its own place, and drew
/// without.)
#[cfg(feature = "hybrid")]
pub fn homeless(s: &smelt_cmd::snap::Snapshot) -> Option<String> {
    let says = s.parts.get("3D").and_then(|w| w.get(0x220 / 4)).is_some_and(|w| w & HAS_SPILL != 0);
    let ours = || s.find(STATE + 8, 2).is_some_and(|(i, k)| s.bufs[i].words[k..k + 2] == [PLACE as u32, 0x4000_0000 | (PLACE >> 32) as u32]);
    (says && ours()).then(|| "refused: ui-spill: the job names memory behind a partial render that only the UI session makes".into())
}

impl Spill {
    /// A finished job of ours made without it, as the session makes it with `SMELT_UI_SPILL=1`: for tools that send recorded jobs.
    pub fn lay(&self, s: &mut smelt_cmd::snap::Snapshot) -> Result<(), String> {
        let no = |what: &str| format!("refused: ui-spill: {what}");
        let (i, k) = s.find(self.store.0, 4).ok_or_else(|| no("no store program in the job"))?;
        let (j, n) = s.find(self.state.0, 8).ok_or_else(|| no("no place for the image state in the job"))?;
        if s.bufs[i].words[k..k + 4] != self.store.1 { return Err(no("the job's store program is not the one we know")) }
        s.bufs[i].words[k..k + 4].copy_from_slice(&self.store.2);
        s.bufs[j].words[n..n + 8].copy_from_slice(&self.state.1);
        self.command(s.parts.get_mut("3D").filter(|w| w.len() > 0x220 / 4).ok_or_else(|| no("no 3D command"))?);
        Ok(())
    }

    /// The words of the 3D command that differ between the vendor's passes with a spill buffer (42 captures) and those without whose colours are transient (56).
    pub fn command(&self, d3: &mut [u32]) {
        d3[0x220 / 4] |= HAS_SPILL;
        d3[0x1f0 / 4] = 0x0800_0001;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_switch_is_read_strictly() {
        assert!(parse("").unwrap().is_vendors());
        assert_eq!(parse("spill, tails,round8").unwrap(), Change { spill: true, tails: true, round8: true, ..VENDORS });
        assert_eq!(parse("local=200:300,global=2000").unwrap(), Change { local: (0x200, 0x300), global: 0x2000, ..VENDORS });
        for bad in ["spil", "local=200", "local=0:60", "local=60:4a", "local=200:400", "global=100", "global=9000", "global=x", "spill=1"] { assert!(parse(bad).is_err(), "{bad}") }
    }

    /// The end of the table in the vendor's own commands, for every pass of capui5, and in a job of ours with 19 changes.
    #[cfg(feature = "hybrid")]
    #[test]
    fn the_scissor_table_ends_where_the_vendors_does() {
        assert_eq!([1, 16, 17, 32, 33, 130].map(|n| scissors_end(n).unwrap() & 0xfff), [0x100, 0x100, 0x180, 0x180, 0x200, 0x500]);
        assert!(scissors_end(0).is_err() && scissors_end(131).is_err());
        let Ok(sp) = std::env::var("PVRSP") else { return println!("SKIP: no $PVRSP") };
        let mut seen = 0;
        for (job, n) in [("n_40", 1), ("s_2", 2), ("s_16", 16), ("s_17", 17), ("s_18", 18), ("s_19", 19), ("s_40", 40), ("s_130", 130), ("w_17", 17), ("w_18", 18), ("w_40", 40), ("w_130", 130)] {
            let Ok(log) = std::fs::read(format!("{sp}/capui5/out/{job}.log")) else { return println!("SKIP: no capui5") };
            let log = String::from_utf8_lossy(&log);
            let words = |what: &str| -> Vec<u32> {
                let x = log.lines().rfind(|l| l.starts_with(&format!("CMD 130.10 {what} "))).unwrap().split(' ').nth(4).unwrap();
                (0..x.len() / 8).map(|i| u32::from_str_radix(&x[8 * i..8 * i + 8], 16).unwrap().swap_bytes()).collect()
            };
            let (ta, d3) = (words("TA"), words("3D"));
            let end = scissors_end(n).unwrap();
            assert_eq!([ta[0x48 / 4], d3[0x98 / 4]], [SCISSORS_AT as u32; 2], "{job}");
            assert_eq!([ta[0x50 / 4], d3[0xa0 / 4], d3[0xa8 / 4]], [end as u32; 3], "{job}");
            assert_eq!([ta[0x4c / 4], ta[0x54 / 4], d3[0x9c / 4], d3[0xa4 / 4], d3[0xac / 4]], [0x80; 5], "{job}");
            seen += 1;
        }
        // The other sizes and format, and viewports: alone, and with a scissor at the same draw. A range of depth alone names nothing.
        for (kind, scale) in [("z832x1792", 1), ("z352x352", 1), ("z390x102", 1), ("h", 1), ("view", 1), ("both", 1), ("depth", 0)] {
            for n in [9, 16, 17, 33, 65] {
                let Ok(log) = std::fs::read(format!("{sp}/capui6/out/{kind}_{n}.log")) else { continue };
                let log = String::from_utf8_lossy(&log);
                let words = |what: &str| -> Vec<u32> {
                    let x = log.lines().rfind(|l| l.starts_with(&format!("CMD 130.10 {what} "))).unwrap().split(' ').nth(4).unwrap();
                    (0..x.len() / 8).map(|i| u32::from_str_radix(&x[8 * i..8 * i + 8], 16).unwrap().swap_bytes()).collect()
                };
                let (ta, d3, end) = (words("TA"), words("3D"), scissors_end(if scale == 0 { 1 } else { n }).unwrap());
                assert_eq!([ta[0x50 / 4], d3[0xa0 / 4], d3[0xa8 / 4], ta[0x48 / 4]], [end as u32, end as u32, end as u32, SCISSORS_AT as u32], "{kind}_{n}");
                seen += 1;
            }
        }
        println!("{seen} passes of the vendor's");
        let Ok(snap) = smelt_cmd::snap::Snapshot::load_tri(&std::path::PathBuf::from(sp).join("hybrid/shadow1/out/all3/smelt-ui/bad-1")) else { return println!("SKIP: no all3") };
        let mut ta = vec![0; 44];
        (ta[0x48 / 4], ta[0x4c / 4], ta[0x50 / 4], ta[0x54 / 4]) = (0x11_f080, 0x80, 0x11_f100, 0x80);
        let mut d3 = snap.parts["3D"].clone();
        assert_eq!(scissors(&snap, &mut ta, &mut d3), Ok((19, 0x80_0011_f180)));
        assert_eq!([ta[0x50 / 4], d3[0xa0 / 4], d3[0xa8 / 4]], [0x11_f180; 3]);
        assert_eq!(d3.iter().zip(&snap.parts["3D"]).filter(|(a, b)| a != b).count(), 2);
        // What `finish` does to a job, and nothing else; what lies behind the stream is not counted.
        let mut t = snap.clone();
        let b = t.bufs.iter_mut().find(|b| b.va == 0xeb_0000_2000).unwrap();
        let n = b.words.len();
        b.words[n - 5..].copy_from_slice(&[0x0900_0000, 1, 1, 2, 0x0a00_0000]);
        let same = t.clone();
        // The screen's session does not lengthen it: such a job is refused there, and one of 16 is not.
        let mut d = smelt_cmd::Desc::new(smelt_cmd::desc::Target { width: 780, height: 1740, tiling: smelt_cmd::desc::Tiling::Linear, format: smelt_cmd::desc::Format::Bgra8 });
        d.layout.state_record = 0x80_0002_0e00;
        let rd = |a: u64, n: usize| t.find(a, n).map(|(i, k)| t.bufs[i].words[k..k + n].to_vec());
        let said = |d: &smelt_cmd::Desc, d3: &[u32]| crowded(d, d3, &rd).unwrap_or_default();
        assert_eq!(said(&d, &snap.parts["3D"]), "refused: ui-scissors: 19 changes of the scissor, a table for 16");
        assert!(said(&d, &d3).contains("in the 3D command"));
        d.layout.geom_b = 0x80_0011_f180;
        assert_eq!(said(&d, &d3), "");
        assert!(crowded(&d, &d3, &|a, n| if a >> 32 == 0xeb { rd(a, n) } else { None }).unwrap().contains("no TA record"));
        assert_eq!(crowded(&d, &d3, &|_, _| None), None);
        assert_eq!((table(&mut t), t.parts["3D"] == d3, t.bufs == same.bufs), (Ok([SCISSORS_AT, 0x80_0011_f180]), true, true));
    }

    /// Size, image state and the two bits of the 3D command are the vendor's, in every capture of these sizes with three colours like iOS's.
    #[cfg(feature = "hybrid")]
    #[test]
    fn the_spill_buffer_is_the_vendors() {
        let Ok(sp) = std::env::var("PVRSP") else { return println!("SKIP: no $PVRSP") };
        let mut n = 0;
        for (job, w, h) in [("x_1000", 780, 1740), ("l_126", 780, 1740), ("d_780x1740", 780, 1740), ("d_832x1792", 832, 1792)] {
            let Ok(log) = std::fs::read(format!("{sp}/capui2/out/{job}.log")) else { return println!("SKIP: no capui2") };
            let log = String::from_utf8_lossy(&log);
            let input = |call: &str| -> Vec<u8> {
                let l = log.lines().rfind(|l| l.contains(call)).unwrap();
                let x = l.split("IN=").nth(1).unwrap().split(' ').next().unwrap();
                (0..x.len() / 2).map(|i| u8::from_str_radix(&x[2 * i..2 * i + 2], 16).unwrap()).collect()
            };
            let at = |b: &[u8], i: usize| u64::from_le_bytes(b[i..i + 8].try_into().unwrap());
            let reserve = input("BR 6.15 ");
            let s = spill(w, h).unwrap();
            assert_eq!((at(&reserve, 8), at(&reserve, 16)), (0x8303, s.size), "{job}");
            let d3: Vec<u32> = {
                let l = log.lines().rfind(|l| l.starts_with("CMD 130.10 3D ")).unwrap().split(' ').nth(4).unwrap();
                (0..l.len() / 8).map(|i| u32::from_str_radix(&l[8 * i..8 * i + 8], 16).unwrap().swap_bytes()).collect()
            };
            if (w, h) == (780, 1740) {
                // round8 on the exact size gives the vendor's words, in both commands.
                let ta = log.lines().rfind(|l| l.starts_with("CMD 130.10 TA ")).unwrap().split(' ').nth(4).unwrap();
                let ta: Vec<u32> = (0..ta.len() / 8).map(|i| u32::from_str_radix(&ta[8 * i..8 * i + 8], 16).unwrap().swap_bytes()).collect();
                let (mut a, mut b) = (ta.clone(), d3.clone());
                (a[0x84 / 4], b[0x68 / 4], b[0x6c / 4]) = (1739 << 16 | 779, 1739 << 16 | 779, 1739 << 16 | 779);
                b[0x74 / 4..0x8c / 4].fill(0);
                round8(w, h, &mut a, &mut b).unwrap();
                assert_eq!((a, b), (ta, d3.clone()), "{job}");
            }
            let mut ours = d3.clone();
            (ours[0x220 / 4], ours[0x1f0 / 4]) = (d3[0x220 / 4] & !0x8_0000, 0x1000_0001);
            s.command(&mut ours);
            assert_eq!(ours, d3, "{job}");
            n += 1;
        }
        assert_eq!(n, 4);
        assert!(spill(390, 870).is_err());
        let s = spill(780, 1740).unwrap();
        assert_eq!(s.state.1[..4], [0x5818_0299, 0x001b_2c18, 0x0800_0000, 0x4000_0080]);
        // The size stays, the address moves; the job's own words are all3's.
        assert_eq!((s.store.1, s.store.1[..2] == s.store.2[..2], s.store.1[2..] == s.store.2[2..]), ([0x0800_019c, 0x8000_0400, 0x6808_019c, 0x8000_4450], true, false));
    }
}
