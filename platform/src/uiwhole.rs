// Included by `uipass`'s tests: whole jobs of ours against the vendor's own of the same draws.
//
// The rule for every new kind of pass or draw (2026-12-24): lines were built from a comparison of the state items alone, and the word of the 0xed entry that differs
// for them was found only when the whole memory was compared. So: the capture's pass is read, our job for it is made from a compile without the new kind, both are
// walked from the commands on, and every word that differs has to have its name and its reason here.

type Words = Vec<(String, Vec<u32>)>;

fn words_at(s: &Snapshot, what: &str, a: u64, n: usize) -> Vec<u32> { rd(s, a, n).unwrap_or_else(|| panic!("{what}: {a:#x} + {n} words is not in memory")) }

fn program_at(s: &Snapshot, what: &str, a: u64) -> Vec<u32> {
    let mut w = Vec::new();
    while w.len() < 0x4000 {
        w.extend(words_at(s, what, a + 4 * w.len() as u64, 1));
        if [0x8000_031c, 0x8000_071c, 0x8000_0b1c, 0x8000_0f1c].contains(w.last().unwrap()) { break }
    }
    w
}

fn code_at(s: &Snapshot, what: &str, a: u64) -> Vec<u32> {
    let w = words_at(s, what, a, 16);
    let n = w.iter().position(|x| x >> 28 == 0xf && x >> 26 & 1 == 1).unwrap_or_else(|| panic!("{what}: no PDS program at {a:#x}"));
    w[..=n].to_vec()
}

/// The two commands of a finished job and all they name but the stream.
fn commands(s: &Snapshot) -> Words {
    let get = |what: &str, a: u64, n: usize| words_at(s, what, a, n);
    let mut out = Words::new();
    let (ta, d3) = (&s.parts["TA"], &s.parts["3D"]);
    let at = |o: usize| PDS + d3[o / 4] as u64;
    out.push(("TA".into(), ta.clone()));
    out.push(("3D".into(), d3.clone()));
    out.push(("TA record".into(), get("TA record", (ta[6] as u64 | (ta[7] as u64) << 32) & MASK40, 4)));
    let eot = get("end of tile", at(0x54), 1);
    out.push(("end-of-tile program".into(), program_at(s, "end of tile", USC + ((eot[0] as u64) << 2))));
    out.push(("end-of-tile data".into(), eot));
    let bg = get("background", at(0x1c8), 2);
    out.push(("background program".into(), program_at(s, "background", USC + ((bg[0] as u64) << 2))));
    out.push(("background start".into(), bg));
    out.push(("background code".into(), code_at(s, "background code", at(0x1cc))));
    let data = get("background data", at(0x1d0), 7);
    for (i, name) in [(0, "background values"), (4, "background states")] {
        // Behind the last DMA lies something else.
        if data[i + 2] & 0xfff != 0 && data[i + 1] == 0x80 { out.push((name.into(), get(name, data[i] as u64 | (data[i + 1] as u64) << 32, (data[i + 2] & 0xfff) as usize))) }
    }
    let values = get("background values", data[0] as u64 | (data[1] as u64) << 32, 1)[0] as u64;
    // The loader of a whole tile begins with something else.
    if values >> 24 == 4 { out.push(("target state".into(), get("target state", 0xf0 << 32 | values << 4, 8))) }
    out.push(("background data".into(), data));
    out
}

/// Where the job's stream starts: a pass of several renders has one for each, a chunk of 2 KiB further on. Without commands, the first.
fn start(s: &Snapshot) -> u64 {
    let Some(ta) = s.parts.get("TA") else { return STREAM };
    let r = words_at(s, "TA record", (ta[6] as u64 | (ta[7] as u64) << 32) & MASK40, 1);
    0xeb_0000_0000 + 8 * words_at(s, "stream chunks", GEN + ((r[0] as u64) << 3), 1)[0] as u64
}

/// Every word from the stream on but texels, vertices and indices, by name, in the order the GPU comes to them.
fn stream(s: &Snapshot) -> Words {
    let get = |what: &str, a: u64, n: usize| words_at(s, what, a, n);
    let code = |what: &str, a: u64| code_at(s, what, a);
    let mut out = Words::new();
    let from = start(s);
    let mut w: Vec<u32> = Vec::new();
    loop {
        assert!(w.len() < 0x8000, "a stream without an end");
        let x = get("stream", from + 4 * w.len() as u64, 2);
        w.push(x[0]);
        // A state of three words has the end's word too; a vertex block follows it.
        if x[0] == 0x0100_c020 && x[1] >> 24 != 8 { break }
    }
    let (mut k, mut done) = (0, 0);
    for i in 1..w.len() - 1 {
        // The draw's record has no size there.
        if w[i] & 0xff00_0fff != 0x0100_0020 || w[i] >> 12 & 0xfff == 0 { continue }
        // Blocks of 6 words, or at the next 2 KiB.
        let six = |at: &mut usize, ok: fn(&[u32]) -> bool| {
            if !ok(&w[*at..*at + 6]) { *at = (*at / 512 + 1) * 512 }
            assert!(ok(&w[*at..*at + 6]), "draw {k}: word {at}");
            *at += 6;
            w[*at - 6..*at].to_vec()
        };
        let mut at = i + 1;
        let v = six(&mut at, |w| w[0] != 0);
        let d = six(&mut at, |w| w[1] >> 24 == 6);
        // A vertex program without constants has no shared block (capcover's `flat`; none of iOS's): `multi::read` does not read such a stream.
        let after = done;
        let j = (after..i).rfind(|&j| w[j] == 0x0800_0000 && w[j + 1] == 0x0480_0000);
        done = at;
        let state = get("state", GEN + ((w[i - 1] as u64) << 2), (w[i] >> 12 & 0xfff) as usize);
        let state = state[..(w[i] >> 12 & 0xfff) as usize / 4].to_vec();
        let mut add = |name: &str, words: Vec<u32>| out.push((format!("draw {k}: {name}"), words));
        if let Some(j) = j {
            add("stream, shared block", w[j..j + 6].to_vec());
            add("shared code", code("shared code", PDS + ((w[j + 2] as u64) << 4)));
        }
        add("stream, between", w[j.map_or(after, |j| j + 6)..i - 1].to_vec());
        add("stream, state", w[i - 1..=i].to_vec());
        add("stream, vertex block", v.clone());
        add("stream, draw", d.clone());
        add("vertex code", code("vertex code", PDS + ((v[2] & 0xff_ffff) as u64) * 16));
        add("record", get("record", GEN + ((d[4] as u64) << 2), if d[3] >> 23 == 1 { 4 } else { 8 }));
        // Items lie in the order of the header's bits; one word each but for some.
        let mut n = 1;
        for b in (0..32).filter(|b| state[0] >> b & 1 == 1) {
            let len = match b { 10 | 23 => 2, 11 => 6, _ => 1 };
            add(&format!("item {b}"), state[n..n + len].to_vec());
            if b == 8 {
                let e = get("0xed entry", IND + 16 * (state[n] & 0xfff) as u64, 4);
                let c = PDS + (((e[0] & !(1 << 31)) as u64) << 4);
                add("0xed entry", e.clone());
                add("pixel program", program_at(s, "pixel program", USC + ((get("pixel start", c, 1)[0] as u64) << 2)));
                if e[1] != 0 { add("fragment code", code("fragment code", PDS + ((e[1] as u64) << 8) + ((e[0] >> 31) as u64) * 0x80)) }
            }
            n += len;
        }
        assert_eq!(n, state.len());
        add("state header", state[..1].to_vec());
        k += 1;
    }
    out.push(("term".into(), get("term", GEN + ((w[w.len() - 2] as u64) << 2), 12)));
    // What the reader makes of the PDS data: DMAs, vertex fetch, constants.
    let Ok(pass) = multi::read(&|a, n| rd(s, a, n), from).map(|r| r.pass) else { return out };
    for (k, d) in pass.draws.iter().enumerate() {
        let p = placeless(&pass.pipes[d.pipe]);
        let text = |x: String| x.bytes().map(u32::from).collect::<Vec<_>>();
        out.push((format!("draw {k}: constants"), d.push.clone().unwrap_or_default()));
        out.push((format!("draw {k}: DMAs"), text(format!("{:x?} {:x?} {:x?} {:x?} {:x?} {:x?}", p.shared_dma, p.frag_dma, p.shared_usc, p.frag_usc, p.lits, p.vertex_data))));
        out.push((format!("draw {k}: vertex program"), usc(&|a, n| rd(s, a, n), &pass.pipes[d.pipe]).unwrap()[0].clone()));
    }
    out
}

/// The words that differ: (name, byte offset, ours, theirs). A block that only one has, or of another length, at offset !0.
fn differences(ours: &Words, theirs: &Words) -> Vec<(String, usize, u32, u32)> {
    let mut v = Vec::new();
    for (n, a) in ours {
        match theirs.iter().find(|x| x.0 == *n) {
            Some((_, b)) => {
                v.extend(a.iter().zip(b).enumerate().filter(|(_, (a, b))| a != b).map(|(i, (a, b))| (n.clone(), 4 * i, *a, *b)));
                if a.len() != b.len() { v.push((n.clone(), !0, a.len() as u32, b.len() as u32)) }
            }
            None => v.push((n.clone(), !0, a.len() as u32, 0)),
        }
    }
    v.extend(theirs.iter().filter(|(n, _)| !ours.iter().any(|x| x.0 == *n)).map(|(n, b)| (n.clone(), !0, 0, b.len() as u32)));
    v
}

/// The renders of a captured pass, one after another: the memory with each one's commands.
fn renders(batch: &str, job: &str) -> Option<Vec<Snapshot>> {
    let s = captured(batch, job)?;
    let log = std::fs::read_to_string(PathBuf::from(std::env::var("PVRSP").ok()?).join(format!("{batch}/out/{job}.log"))).ok()?;
    let of = |part: &str| log.lines().filter_map(|l| l.strip_prefix(&format!("CMD 130.10 {part} "))).map(|l| {
        let x = l.split(' ').nth(1).unwrap();
        (0..x.len() / 8).map(|i| u32::from_str_radix(&x[8 * i..8 * i + 8], 16).unwrap().swap_bytes()).collect::<Vec<u32>>()
    }).collect::<Vec<_>>();
    Some(of("TA").into_iter().zip(of("3D")).map(|(ta, d3)| {
        let mut s = s.clone();
        for (p, w) in [("TA", ta), ("3D", d3)] { let n = s.parts[p].len(); s.parts.insert(p, w[..n].to_vec()); }
        s
    }).collect())
}

fn captured(batch: &str, job: &str) -> Option<Snapshot> {
    let d = PathBuf::from(std::env::var("PVRSP").ok()?).join(batch).join("out");
    Snapshot::load_capture(&d, job).or_else(|_| Snapshot::load_va(&d.join(format!("{job}.va.ta3d")))).ok()
}

/// Our finished jobs for a pass of these draws, into a target of `size`: one, or its parts. The pipeline comes from `compile`: a job of the vendor's with the same shaders, without what is tested.
fn ours_for(draws: Vec<(multi::Draw, Test)>, compile: &Snapshot, size: (u32, u32), load: bool, depth: Option<Depth>) -> Vec<Snapshot> {
    let (dir, base) = base().expect("pm4");
    let r = |a, n| rd(compile, a, n);
    let from = multi::read(&r, STREAM).unwrap().pass;
    let f = vcown::find_programs(&as_compile(compile, &from.pipes[0], from.draws[0].push.as_ref().unwrap())).unwrap();
    let p = Programs::new(ARENA).add(&f).unwrap().pipeline;
    // The captures' push blocks hold plain constants, which no field of metal2vulkan's is: described as the address of a buffer where each stage's load begins, and
    // nothing behind it.
    let range = |d: &[multi::Dma]| d.iter().find_map(|d| match d.src { Src::Push(o) => Some((o, o + 4 * d.words)), _ => None });
    let ranges = [range(&p.shared_dma), range(&p.frag_dma)];
    let push = Push { len: ranges.iter().flatten().map(|r| r.1).max().unwrap(), ranges, bindings: vec![Binding { binding: 0, slot: 0, stride: Some(16) }],
        fields: [Stage::Vertex, Stage::Fragment].into_iter().zip(ranges).filter_map(|(stage, r)| Some(Field { stage, offset: r?.0, kind: Kind::Buffer { slot: 0, mask: 0 } })).collect(), ..Default::default() };
    let mut pipes = Pipes::default();
    let mut pipe = pipes.add(&f, push).unwrap();
    if draws.iter().any(|d| d.0.topology == Topology::Lines) { pipes.lines(&mut pipe).unwrap() }
    // Which vertices they are says nothing here.
    let last = draws.iter().map(|(d, _)| d.first + d.count).max().unwrap();
    let mut ui = Ui { depth, width: size.0, height: size.1, format: BGRA8, load, undefined: false, clear: [0; 2], pipes: vec![pipe], draws: vec![],
        buffers: vec![Arc::new(vec![0; 16 * last as usize])], textures: vec![], samplers: vec![] };
    let tests: Vec<Test> = draws.iter().map(|x| x.1).collect();
    for (d, _) in &draws {
        let buffers = [Stage::Vertex, Stage::Fragment].map(|s| ((s, 0), Bind { buffer: 0, offset: 0 })).into();
        ui.draws.push(Draw { pipe: 0, buffers, textures: BTreeMap::new(), samplers: BTreeMap::new(), topology: d.topology,
            index: None, count: d.count, instances: d.instances, first: d.first, base_vertex: 0, scissor: Rect { x: 0, y: 0, w: size.0, h: size.1 }, viewport: size });
    }
    if depth.is_some() { ui = with_tests(ui, &tests).unwrap() }
    let program = std::fs::read(PathBuf::from(std::env::var("PVRSP").unwrap()).join("hybrid/ui-refusals/reload2.bin")).unwrap();
    let words = program.chunks_exact(4).map(|c| u32::from_le_bytes(c.try_into().unwrap())).collect::<Vec<_>>();
    let c0 = ui.pipes[0].colour0.unwrap();
    let reload = Reload(BTreeMap::from([((BGRA8, c0), words)]));
    let to = target_for(size.0, size.1);
    parts(&ui).unwrap().unwrap_or_else(|| vec![ui]).iter().map(|ui| {
        let job = build(&base, &pipes, ui, Some(&reload)).unwrap();
        let (kicker, _) = crate::hybrid::tests::kicker_into(&dir, region());
        let (desc, s) = kicker.on(to, target_format(BGRA8).unwrap()).finish_as(to, &job.snap, ui.load).map_err(|e| format!("{e:?}")).unwrap();
        // As a session that maps a depth buffer has it (`pvrexec::map_depth`).
        let hidden: Vec<_> = crate::pvrexec::reserved(&desc).into_iter().chain(depth.map(|_| DEPTH_AT)).collect();
        check(&base, &s, &job, ui, &pipes, &desc, &hidden).unwrap();
        s
    }).collect()
}

/// What each draw of a capture asks of depth and stencil, from its state items, which come only where they change.
fn tests_of(s: &Words) -> Vec<Test> {
    let mut now: BTreeMap<u32, u32> = BTreeMap::new();
    (0..s.iter().filter(|x| x.0.ends_with(": record")).count()).map(|k| {
        for (n, w) in s { if let Some(i) = n.strip_prefix(&format!("draw {k}: item ")) { now.insert(i.parse().unwrap(), w[0]); } }
        Test { item1: now[&1] & Test::ITEM1, stencil: (now[&0] >> 18 & 1 == 1).then(|| now[&2]) }
    }).collect()
}

/// Why a word of ours is another than the vendor's; None: nobody has looked at it. `other`: the capture has another program than ours, one without a varying and
/// without constants for its vertices.
fn reason(name: &str, at: usize, ours: u32, theirs: u32, other: bool) -> Option<&'static str> {
    let x = ours ^ theirs;
    let name = name.split_once(": ").filter(|n| n.0.starts_with("draw ")).map_or(name, |n| n.1);
    Some(match (name, at) {
        ("TA", 0x10 | 0x18 | 0xa0) | ("3D", 0x54 | 0x90 | 0x1c8 | 0x1cc | 0x1d0 | 0x1e0 | 0x1e4 | 0x1e8) | ("TA record", 0 | 8) => "where a buffer lies",
        ("end-of-tile program", 0 | 4) | ("target state", 8) | ("background values", 0) => "where the target or its state lies",
        ("background start" | "background data", 0) => "where the loader or its data lies",
        ("3D", 0xb8 | 0xc0 | 0xc8 | 0xd0) => "where the depth buffer lies",
        ("TA", 0x84) | ("3D", 0x68 | 0x6c | 0x74..=0x88) => "the size: the vendor rounds it up to 8 with several attachments (`kickopts`, round8); all our runs drew with these",
        ("3D", 0x1f0) => "the partial render's program; none of our passes has one",
        ("3D", 0x220) if x == 0x8_0000 => "a buffer for a partial render (`kickopts`, spill); none of our passes has one",
        ("background states", _) | ("background data", 0x10 | 0x14 | 0x18) => "iOS's loader reads the target's state a second time, as capshare1's `p3_ld_*` do",
        ("stream, shared block" | "stream, vertex block" | "stream, draw", 8 | 0x10) | ("stream, state", 0) => "where the draw's blocks lie",
        ("item 8", 0) if x & !0xfff == 0 => "which 0xed entry",
        ("0xed entry", 0 | 0xc) if !other => "where the pixel program's start and iterators lie",
        ("stream, between", 0x1c) | ("item 11", 0xc) if x == 1 << 31 || ours >> 16 == 2 * (theirs >> 16) => "metal2vulkan's viewport is upside down, capcover's is not",
        ("constants", _) => "capcover's plain constants; ours has an address there",
        // What follows is of the program alone.
        ("TA", 0x5c) if other && x == 0x1_0000 => "a varying",
        ("stream, shared block" | "shared code", _) if other => "constants for the vertices",
        ("stream, vertex block", 0) | ("item 17" | "item 18" | "item 8" | "0xed entry" | "pixel program", _) if other => "a varying, and another pixel program",
        ("item 7" | "fragment code", _) | ("stream, state", 4) if other => "constants for the pixels: their place, and the state block's length with it",
        ("state header", 0) if other && x == 1 << 7 => "item 7 is there or not",
        ("term", 0x14) if other && ours - theirs == 11 * 6 / 2 => "the stream's length in 8 bytes: a block of constants for the vertices at each of 11 draws",
        ("DMAs" | "vertex program", _) if other && theirs == 0 => "not read: `multi::read` knows no stream without constants for the vertices",
        _ => return None,
    })
}

/// [`reason`] for render `k` of a pass the vendor made `of` renders of. Between them it keeps the whole tile, the way it does for a partial render: each but the last
/// stores it, each but the first loads it. Ours are passes of their own that load and store colour 0. `small`: the capture's target is smaller than ours.
fn reason_split(name: &str, at: usize, ours: u32, theirs: u32, k: usize, of: usize, small: bool) -> Option<&'static str> {
    let x = ours ^ theirs;
    let after = name.split_once(": ").filter(|n| n.0.starts_with("draw ")).map(|n| n.1);
    reason(name, at, ours, theirs, false).or_else(|| Some(match (after.unwrap_or(name), at) {
        ("3D", 0x4c | 0x50) if x == 0x40 => "a whole tile is kept, or an attachment cleared in memory (as `pass_words` says of pm4)",
        ("3D", 0xf8 | 0xfc | 0x10c) | ("end-of-tile program" | "end-of-tile data", _) if k + 1 < of => "the whole tile is stored for the next render",
        ("background program" | "background start" | "background values" | "background data" | "background code" | "target state", _) if k > 0 => "the whole tile is loaded from the render before",
        ("TA", 0x48 | 0x50) | ("3D", 0x98 | 0xa0 | 0xa8) if theirs - ours == 0x100 * k as u32 => "each render has a table of scissors of its own",
        ("TA", 0xa4) if ours == 0 && theirs as usize == k / 2 * 2 => "the render's number in its pass, in twos; ours are passes of their own",
        ("term", 0x10) if theirs - ours == 0x100 * k as u32 => "where the stream lies: 2 KiB further on for each render",
        ("end-of-tile data", 0) => "where the end-of-tile program lies",
        // capcover binds the pipeline again at every draw, and a kind's pipeline is an object of its own, though its program is another's.
        ("item 0", usize::MAX) if (ours, theirs) == (0, 1) => "the pipeline is bound again: item 0 comes again",
        ("item 8" | "0xed entry" | "pixel program", usize::MAX) if ours == 0 => "points have a pipeline of their own there: an entry of its own",
        ("state header", 0) if x & !0x101 == 0 && theirs & x == x => "items 0 and 8 come again",
        ("stream, state", 4) if theirs - ours == 0x4000 * (1 + (theirs - ours == 0x8000) as u32) => "items 0 and 8 come again",
        ("background program" | "background start" | "background values" | "background data", _) if small => "two attachments there; ours clears the words of three, as in every such pass we drew",
        ("3D" | "TA" | "term" | "target state" | "end-of-tile program", _) if small => "the target's size: ours is always a large one",
        _ => return None,
    }))
}

#[test]
fn whole_jobs_are_the_vendors() {
    let load = |n: &str| { let (a, b) = n.split_once('/').unwrap(); captured(a, b) };
    let Some(plain) = load("capui7/r_100") else { return println!("SKIP: no captures") };
    let drawn = multi::read(&|a, n| rd(&plain, a, n), STREAM).unwrap().pass.draws.remove(0);
    // How many words differ, each with its reason.
    let named = |what: &str, v: Vec<(String, usize, u32, u32)>, other: bool| {
        let mut why: BTreeMap<&str, usize> = BTreeMap::new();
        let mut unnamed = Vec::new();
        for (n, o, a, b) in &v { match reason(n, *o, *a, *b, other) { Some(r) => *why.entry(r).or_default() += 1, None => unnamed.push(format!("{n} +{o:#x}: {a:08x}, the vendor's {b:08x}")) } }
        for (r, n) in &why { println!("WHOLE {what}: {n} words: {r}") }
        assert!(unnamed.is_empty(), "{what}: {unnamed:#?}");
        v.len()
    };
    let ours = ours_for(vec![(drawn.clone(), Test::NONE)], &plain, TARGET, true, None).remove(0);
    assert_eq!(named("triangles, commands", differences(&commands(&ours), &commands(&plain)), false), 34);
    assert_eq!(named("triangles, stream", differences(&stream(&ours), &stream(&plain)), false), 22);
    // Lines and points, from the compile of a triangle: what the vendor changes for them, ours have, and nothing else (capui7).
    for (name, topology, count) in [("capui7/q_126", Topology::Lines, 126), ("capui7/q_238", Topology::Lines, 238), ("capui7/q_364", Topology::Lines, 364), ("capui7/o_136", Topology::Points, 136),
        ("capui7/o_155", Topology::Points, 155), ("capui7/o_245", Topology::Points, 245), ("capui7/o_676", Topology::Points, 676)] {
        let Some(cap) = load(name) else { return println!("SKIP: no {name}") };
        let ours = ours_for(vec![(multi::Draw { topology, count, ..drawn.clone() }, Test::NONE)], &plain, TARGET, true, None).remove(0);
        assert_eq!(named(&format!("{name}, commands"), differences(&commands(&ours), &commands(&cap)), false), 34);
        assert_eq!(named(&format!("{name}, stream"), differences(&stream(&ours), &stream(&cap)), false), 22);
    }
    // Passes with lines and others, iOS's own four shapes first: as many jobs of ours as the vendor has renders, with the same draws in each.
    for (name, size, n) in [("j_ios1", TARGET, 3), ("j_ios2", (190, 298), 3), ("j_ios3", (72, 44), 5), ("j_ios4", TARGET, 2), ("j_tlt", TARGET, 3), ("j_lt", TARGET, 2), ("j_pl", TARGET, 2), ("j_tp", TARGET, 1)] {
        let Some(theirs) = renders("capui8", name) else { return println!("SKIP: no {name}") };
        let draws = theirs.iter().flat_map(|s| multi::read(&|a, n| rd(s, a, n), start(s)).unwrap().pass.draws).map(|d| (d, Test::NONE)).collect();
        // The two smaller ones are cleared.
        let ours = ours_for(draws, &plain, size, size == TARGET, None);
        assert_eq!((ours.len(), theirs.len()), (n, n), "{name}");
        for (k, (a, b)) in ours.iter().zip(&theirs).enumerate() {
            let lines = multi::read(&|x, n| rd(b, x, n), start(b)).unwrap().pass.draws[0].topology == Topology::Lines;
            assert_eq!([a, b].map(|s| [s.parts["3D"][0x44 / 4], s.parts["3D"][0x48 / 4]]), [[if lines { 0x78_4000 } else { 0x78_7000 }; 2]; 2], "{name}, render {k}");
            for (part, v) in [("commands", differences(&commands(a), &commands(b))), ("stream", differences(&stream(a), &stream(b)))] {
                let mut why: BTreeMap<&str, usize> = BTreeMap::new();
                let mut unnamed = Vec::new();
                for (n, o, x, y) in &v {
                    match reason_split(n, *o, *x, *y, k, theirs.len(), size != TARGET) { Some(r) => *why.entry(r).or_default() += 1, None => unnamed.push(format!("{n} +{o:#x}: {x:08x}, the vendor's {y:08x}")) }
                }
                for (r, n) in &why { println!("WHOLE {name}, render {k}, {part}: {n} words: {r}") }
                assert!(unnamed.is_empty(), "{name}, render {k}, {part}: {unnamed:#?}");
            }
        }
    }
    // Depth and stencil: 11 draws with the nine states of iOS's passes, at both targets. The capture's program is another than the compile's; that a depth buffer
    // changes nothing of a program, the vendor's two jobs with and without one say (capui1 `z_478x243_*`, hybrid/cover/vendordiff.py).
    for (name, size, words) in [("capui2/d_780x1740", TARGET, 39), ("capui2/d_832x1792", WIDE, 31)] {
        let Some(cap) = load(name) else { return println!("SKIP: no {name}") };
        let theirs = stream(&cap);
        let tests = tests_of(&theirs);
        assert_eq!(tests.len(), 11);
        assert!(tests[..5].iter().all(|t| t.stencil.is_none()) && tests[5..].iter().all(|t| t.stencil.is_some()));
        let draws = tests.iter().enumerate().map(|(k, t)| (multi::Draw { count: 6, first: 6 * k as u32, ..drawn.clone() }, *t)).collect();
        let ours = ours_for(draws, &plain, size, true, Some(Depth { clear: 0, stencil: 0 })).remove(0);
        assert_eq!(named(&format!("{name}, commands"), differences(&commands(&ours), &commands(&cap)), true), words);
        named(&format!("{name}, stream"), differences(&stream(&ours), &theirs), true);
    }
}

/// ASTC's captures are of memory alone, without commands. So from three sides: our job that samples an ASTC texture differs from the one that samples BGRA8 in the
/// image entry and the texels alone, as the vendor's two do (`t10_780x1740`, `a_780x1740`: hybrid/cover/vendordiff.py); the entry is the vendor's; and so is every
/// byte of the texels' memory, at the three captured sizes.
#[cfg(feature = "astc")]
#[test]
fn an_astc_texture_changes_its_entry_and_its_texels_alone() {
    let Some((base, pipes, mut ui, ..)) = small(None) else { return println!("SKIP: no recorded grabs") };
    let (dir, _) = super::tests::base().unwrap();
    let mut finish = |t: Texture| {
        let at;
        // The last one, so that no other moves. The same word in both: it is the constant the program is given, and names the format.
        let last = ui.textures.last_mut().unwrap();
        *last = Texture { word: last.word, ..t };
        at = IMAGES + 0x20 * (IMAGE_FIRST + ui.textures.len() - 1) as u64;
        let job = build(&base, &pipes, &ui, None).unwrap();
        let (kicker, _) = crate::hybrid::tests::kicker_into(&dir, region());
        (kicker.on(TARGET, target_format(BGRA8).unwrap()).finish_as(TARGET, &job.snap, false).map_err(|e| format!("{e:?}")).unwrap().1, at)
    };
    let mut n = 0;
    for (name, w, h) in [("a_780x1740", 780u32, 1740u32), ("a_162x162", 162, 162), ("a_342x162", 342, 162)] {
        let Some(cap) = captured("capui2", name) else { return println!("SKIP: no {name}") };
        // capcover's blocks: one colour each, which says the block's place.
        let (bw, bh) = (w.div_ceil(4), h.div_ceil(4));
        let blocks: Vec<u8> = (0..bh).flat_map(|y| (0..bw).flat_map(move |x| {
            let place = [x & 255, y & 255, (x >> 8 & 3) | (y >> 8 & 3) << 2].map(|v| 257 * v as u16);
            [0xfdfc, 0xffff, 0xffff, 0xffff, place[0], place[1], place[2], 0xffff].into_iter().flat_map(u16::to_le_bytes)
        })).collect();
        let t = Texture { format: ASTC, swizzle: [2, 3, 4, 5], width: w, height: h, word: 0, levels: 1, bytes: Arc::new(blocks.clone()) };
        let (a, entry) = finish(t.clone());
        let (b, _) = finish(Texture { format: BGRA8 as u32, bytes: Arc::new(vec![7; (w * h * 4) as usize]), ..t });
        assert_eq!((differences(&commands(&a), &commands(&b)), differences(&stream(&a), &stream(&b))), (vec![], vec![]), "{name}");
        for x in &a.bufs {
            let y = b.bufs.iter().find(|y| y.va == x.va);
            let differ: Vec<u64> = match y { Some(y) => (0..x.words.len()).filter(|&i| Some(&x.words[i]) != y.words.get(i)).map(|i| x.va + 4 * i as u64).collect(), None => vec![x.va] };
            let other: Vec<_> = differ.iter().filter(|va| !((entry..entry + 0x20).contains(*va) || **va >> 32 == DATA_VA >> 32 && **va >= DATA_VA)).take(8).map(|&va| (va, rd(&a, va, 1), rd(&b, va, 1))).collect();
            assert!(other.is_empty(), "{name}: {other:x?}");
        }
        let (ours, theirs) = (rd(&a, entry, 8).unwrap(), rd(&cap, 0xf0_4001_00a0, 8).unwrap());
        let places = |e: &[u32]| [e[0], e[1], e[3] & !0xff, e[4], e[5], e[6], e[7]];
        assert_eq!(places(&ours), places(&theirs), "{name}");
        let at = theirs[2] as u64 | (theirs[3] as u64 & 0xff) << 32;
        let texels = uimips::place_blocks(&blocks, w, h).unwrap();
        let mut seen = 0;
        for x in cap.bufs.iter().filter(|x| (at..at + texels.len() as u64).contains(&x.va)) {
            let from = (x.va - at) as usize;
            let bytes: Vec<u8> = x.words.iter().flat_map(|w| w.to_le_bytes()).take(texels.len() - from).collect();
            assert!(bytes == texels[from..from + bytes.len()], "{name}: texels from {from:#x}");
            seen += bytes.len();
        }
        assert_eq!(seen, texels.len(), "{name}: the dump has all of them");
        let of = ours[2] as u64 | (ours[3] as u64 & 0xff) << 32;
        let mine: Vec<u8> = (0..texels.len() as u64).step_by(0x1000).flat_map(|o| rd(&a, of + o, 0x400).unwrap()).flat_map(u32::to_le_bytes).take(texels.len()).collect();
        let bad = mine.iter().zip(&texels).position(|(a, b)| a != b);
        assert!(bad.is_none(), "{name}: ours at {of:#x} from {bad:x?}");
        n += 1;
    }
    assert_eq!(n, 3);
}

/// BGR10_XR in rows: the entry is the captured one at the three sizes, but for its address and the alpha, which metal2vulkan's view of it gives as one where capcover's
/// reads the texture's; and our job that samples it differs from the one with BGRA8 in that entry and the texels alone. The vendor's pixel program is the same for
/// A2R10G10B10 and other formats (`t10_780x1740` and `a_780x1740`, hybrid/cover/vendordiff.py).
#[test]
fn a_ten_bit_texture_has_the_captured_entry() {
    let Some((base, pipes, mut ui, ..)) = small(None) else { return println!("SKIP: no recorded grabs") };
    let (dir, _) = super::tests::base().unwrap();
    for (name, w, h) in [("t10_780x1740", 780u32, 1740u32), ("t10_195x435", 195, 435), ("t10_116x116", 116, 116)] {
        let Some(cap) = captured("capui2", name) else { return println!("SKIP: no {name}") };
        let theirs = rd(&cap, 0xf0_4001_00a0, 8).unwrap();
        let mut finish = |format: u32| {
            let last = ui.textures.last_mut().unwrap();
            *last = Texture { format, swizzle: [2, 3, 4, 5], width: w, height: h, word: TEN_BITS << 16 | last.word & 0xffff, levels: 1, bytes: Arc::new((0..w * h * 4).map(|i| (i * 7) as u8).collect()) };
            let at = IMAGES + 0x20 * (IMAGE_FIRST + ui.textures.len() - 1) as u64;
            let job = build(&base, &pipes, &ui, None).unwrap();
            let (kicker, _) = crate::hybrid::tests::kicker_into(&dir, region());
            (kicker.on(TARGET, target_format(BGRA8).unwrap()).finish_as(TARGET, &job.snap, false).map_err(|e| format!("{e:?}")).unwrap().1, at)
        };
        let ((a, at), (b, _)) = (finish(TEN_BITS), finish(BGRA8 as u32));
        let ours = rd(&a, at, 8).unwrap();
        // Bits 3 to 5 of the first word choose the alpha: 3 is the texture's, 4 one.
        assert_eq!((theirs[0] >> 3 & 7, ours[0] >> 3 & 7), (3, 4), "{name}");
        let rest = |e: &[u32]| [e[0] & !0x38, e[1], e[3] & !0xff, e[4], e[5], e[6], e[7]];
        assert_eq!(rest(&ours), rest(&theirs), "{name}");
        assert_eq!((differences(&commands(&a), &commands(&b)), differences(&stream(&a), &stream(&b))), (vec![], vec![]), "{name}");
        for x in &a.bufs {
            let y = b.bufs.iter().find(|y| y.va == x.va).unwrap();
            let other: Vec<u64> = x.words.iter().zip(&y.words).enumerate().filter(|(_, (p, q))| p != q).map(|(i, _)| x.va + 4 * i as u64).filter(|va| !(at..at + 0x20).contains(va)).collect();
            assert!(other.is_empty(), "{name}: {:x?}", other.first());
        }
    }
    let last = ui.textures.last_mut().unwrap();
    (last.format, last.word) = (TEN_BITS, 80 << 16);
    assert!(build(&base, &pipes, &ui, None).err().unwrap().contains("ui-texture-format:554: the texture's word"));
}

/// A pass that clears and draws nothing: stream and term block are the vendor's (four of its passes, sizes from 92x20 to 832x1792, and the one below), and the commands
/// differ from those of a pass that draws where the vendor's do (capempty: five such passes of one sample, three beside the same pass with a draw, and `$PVRSP/tri` `r05_clear`).
#[test]
fn a_clear_without_a_draw_is_the_vendors() {
    let Some((dir, base)) = base() else { return println!("SKIP: no pm4 files") };
    let pipes = Pipes::default();
    let clear = |width: u32, height: u32, format: u64| Ui { depth: None, width, height, format, load: false, undefined: false, clear: [0xff33_6699, 0], pipes: vec![], draws: vec![], buffers: vec![], textures: vec![], samplers: vec![] };
    let finish = |ui: &Ui| {
        let job = build(&base, &pipes, ui, None).unwrap();
        let size = target_for(ui.width, ui.height);
        let (kicker, _) = crate::hybrid::tests::kicker_into(&dir, region());
        let kicker = kicker.on(size, target_format(ui.format).unwrap());
        let (desc, s) = kicker.finish_as(size, &job.snap, false).map_err(|e| format!("{e:?}")).unwrap();
        check(&base, &s, &job, ui, &pipes, &desc, &crate::pvrexec::reserved(&desc)).unwrap();
        (desc, s, job)
    };
    // The end word alone, and the term block it names: 12 words, one chunk of 8 bytes, one chunk. The size is the capture's, not our target's.
    let ends = |s: &Snapshot| {
        let w = rd(s, STREAM, 2).unwrap();
        (w[1], rd(s, GEN + ((w[0] as u64) << 2), 12).unwrap())
    };
    let mut seen = 0;
    for (batch, name, w, h) in [("cap27h1", "h1_clr", 32u32, 32u32), ("cap28", "s2_92x20_clr", 92, 20), ("cap28", "s4_832x1792_clr", 832, 1792), ("cap29", "f1_102x222_clr", 102, 222)] {
        let Some(cap) = captured(batch, name) else { continue };
        let ui = clear(w, h, RGBA16F);
        let (theirs, mut ours) = (ends(&cap), ends(&finish(&ui).1));
        if target_for(w, h) != (w, h) { ours.1[1] = smelt_cmd::draws::term_extent(w, h) }
        assert_eq!(ours, theirs, "{name}");
        seen += 1;
    }
    println!("CLEAR {seen} of 4 streams compared");

    const TA_ZERO: [usize; 5] = [0x48, 0x4c, 0x50, 0x54, 0x5c];
    const D3: [(usize, u32); 8] = [(0x44, 0x0078_4000), (0x48, 0x0078_4000), (0x98, 0), (0x9c, 0), (0xa0, 0), (0xa4, 0), (0xa8, 0), (0xac, 0)];
    let as_known = |ta: &[u32], d3: &[u32], what: &str| {
        for o in TA_ZERO { assert_eq!(ta[o / 4], 0, "{what}: TA +{o:#x}") }
        for (o, w) in D3 { assert_eq!(d3[o / 4], w, "{what}: 3D +{o:#x}") }
    };
    let mut seen = 0;
    for name in ["e_780x1740", "e_812x164", "e_colour", "e_64x64", "e_half", "e_s4", "e_s2", "e_load"] {
        let Some(cap) = captured("capempty", name) else { continue };
        as_known(&cap.parts["TA"], &cap.parts["3D"], name);
        assert_eq!(ends(&cap).0, 0x0100_c020, "{name}");
        seen += 1;
    }
    println!("CLEAR {seen} of 8 commands compared");
    // All else that differs from the same pass with a draw is where the data of the end of tile and the background lie, and the kernel's own word (TA +0xa0). TA +0x5c is 0 with these draws too: their vertex program gives
    // the position alone (capui4).
    for name in ["780x1740", "colour", "half", "s4"] {
        let (Some(a), Some(b)) = (captured("capempty", &format!("e_{name}")), captured("capempty", &format!("g_{name}"))) else { continue };
        let differ = |part: &str| (0..a.parts[part].len()).filter(|&i| a.parts[part][i] != b.parts[part][i]).map(|i| 4 * i).collect::<Vec<_>>();
        let (ta, d3) = (differ("TA"), differ("3D"));
        println!("CLEAR {name}: TA {ta:x?} 3D {d3:x?}");
        assert!(ta.iter().all(|o| TA_ZERO.contains(o) || *o == 0xa0) && d3.iter().all(|o| D3.iter().any(|x| x.0 == *o) || [0x54, 0x1d0, 0x1e8].contains(o)), "{name}: TA {ta:x?} 3D {d3:x?}");
    }

    let words = |name: &str, at: u32| -> Option<Vec<u32>> {
        let log = std::fs::read(PathBuf::from(std::env::var("PVRSP").ok()?).join(format!("tri/{name}.log"))).ok()?;
        let log = String::from_utf8_lossy(&log);
        let x = log.lines().rfind(|l| l.starts_with(&format!("PTR 130.10 +{at} ")))?.split(' ').nth(4)?;
        Some((0..x.len() / 8).map(|i| u32::from_str_radix(&x[8 * i..8 * i + 8], 16).unwrap().swap_bytes()).collect())
    };
    let (Some(ta), Some(d3), Some(ta1), Some(d31)) = (words("r05_clear", 120), words("r05_clear", 104), words("r02_base", 120), words("r02_base", 104)) else { return println!("SKIP: no r05_clear") };
    // The TA command is 176 bytes; what the log has behind it is not its own. +0xa0 is the kernel's, 3D +0x54 names the end-of-tile data, which lies in front of the draws' with us.
    let differ = |a: &[u32], b: &[u32], n: usize, but: usize| (0..n).filter(|&i| a[i] != b[i] && i != but / 4).map(|i| 4 * i).collect::<Vec<_>>();
    assert_eq!((differ(&ta, &ta1, 44, 0xa0), differ(&d3, &d31, 64, 0x54)), (vec![0x48, 0x4c, 0x50, 0x54, 0x5c], vec![0x44, 0x48, 0x98, 0x9c, 0xa0, 0xa4, 0xa8, 0xac]));
    for (w, h) in [(780, 1740), (812, 164), (396, 396)] {
        let ui = clear(w, h, BGRA8);
        let (desc, s, job) = finish(&ui);
        let ours = smelt_cmd::build::ta(&desc, 0).words;
        as_known(&ours, &s.parts["3D"], &format!("{w}x{h}"));
        // A table of scissors, or its absence, is asked of every job.
        let mut t = s.clone();
        t.parts.get_mut("3D").unwrap()[0xa0 / 4] = 0x11_f100;
        assert!(check(&base, &t, &job, &ui, &pipes, &desc, &crate::pvrexec::reserved(&desc)).is_err());
    }
    for bad in [Ui { load: true, ..clear(64, 64, BGRA8) }, Ui { undefined: true, ..clear(64, 64, BGRA8) }] {
        assert!(build(&base, &pipes, &bad, None).err().unwrap().starts_with("refused: ui-empty"));
    }
}

/// A pass that loads into a part of its target is the job of the whole pass with its draws cut (`uilive::plan`): the loader still covers the whole target, both
/// commands and all they name are the same, and of the stream only the rectangles and the tiles they touch are others.
#[test]
fn a_part_that_loads_cuts_the_draws_and_not_the_loader() {
    let Some((base, pipes, mut ui, _, _, whole)) = small(Some(0)) else { return println!("SKIP: no recorded grabs") };
    let (dir, _) = super::tests::base().unwrap();
    assert!(ui.load && ui.draws.iter().all(|d| d.scissor.w > 0 && d.scissor.h > 0));
    let reach = |d: &Draw| (d.scissor.x + d.scissor.w, d.scissor.y + d.scissor.h);
    // Through the middle of what the draws reach, so that each is cut or left whole.
    let part = ui.draws.iter().map(reach).fold((0, 0), |a, b| (a.0.max(b.0), a.1.max(b.1)));
    let part = (part.0.div_ceil(2) + 1, part.1.div_ceil(2) + 1);
    let mut cut = 0;
    ui.draws.retain_mut(|d| {
        let s = &mut d.scissor;
        let was = *s;
        (s.x, s.y) = (s.x.min(part.0), s.y.min(part.1));
        (s.w, s.h) = (s.w.min(part.0 - s.x), s.h.min(part.1 - s.y));
        cut += (*s != was) as usize;
        s.w > 0 && s.h > 0
    });
    assert!(cut > 0 && !ui.draws.is_empty(), "{part:?}");
    let reload = Reload(BTreeMap::from([((BGRA8, 0), vec![1; 19])]));
    let job = build(&base, &pipes, &ui, Some(&reload)).unwrap();
    let (kicker, _) = crate::hybrid::tests::kicker_into(&dir, region());
    let to = target_for(ui.width, ui.height);
    let (desc, s) = kicker.on(to, target_format(BGRA8).unwrap()).finish_as(to, &job.snap, true).map_err(|e| format!("{e:?}")).unwrap();
    check(&base, &s, &job, &ui, &pipes, &desc, &crate::pvrexec::reserved(&desc)).unwrap();
    let differ: Vec<_> = differences(&commands(&s), &commands(&whole)).into_iter().filter(|(n, ..)| !matches!(n.as_str(), "TA record" | "background data")).collect();
    assert_eq!(differ, [], "but for where the constants lie, which fewer draws move");
    for (n, o, a, b) in differences(&stream(&s), &stream(&whole)).iter().filter(|(n, ..)| n.starts_with("draw 0: ")) {
        assert!(matches!(n.as_str(), "draw 0: stream, between" | "draw 0: item 10"), "{n} +{o:#x}: {a:08x}, {b:08x}");
    }
}

/// Every pass of iOS's in the recorded grabs as a finished, checked job, cleared and loaded, one line with its hash: all memory it brings, and both commands. That a
/// branch changes nothing while its switches are off shows by the same lines from the tree it goes into:
/// `cargo test --offline --features .. --lib -- every_recorded_job --nocapture | grep '^JOB '`, sorted, from both.
#[test]
fn every_recorded_job_by_hash() {
    use sha2::Digest;
    let Some((dir, base)) = base() else { return println!("SKIP: no pm4") };
    let g = grabs();
    let (pipes, kept) = compiles(&g);
    let (kicker, _) = crate::hybrid::tests::kicker_into(&dir, region());
    let reload = Reload(BTreeMap::from([((BGRA8, 0), vec![1; 19]), ((BGRA8, 2), loader(&g).map_or(vec![2; 18], |l| l.0)), ((RGBA16F, 0), vec![3; 15])]));
    let (mut n, mut no, mut all, mut seen) = (0, BTreeMap::<String, usize>::new(), sha2::Sha256::new(), std::collections::BTreeSet::new());
    for (name, s) in g {
        for b in s.bufs.iter().filter(|b| b.va >> 32 == 0xeb && b.words.len() > 0x400) {
            for o in (0..b.words.len()).step_by(512) {
                let Ok(r) = multi::read(&|a, k| rd(s, a, k), b.va + 4 * o as u64) else { continue };
                let rec = Recording { s, index: Default::default() };
                let Ok((mut ui, _)) = translate(&rec, &r.pass, &kept) else { continue };
                if ui.draws.is_empty() || !seen.insert(format!("{:?}", r.pass)) { continue }
                for load in [false, true] {
                    ui.load = load;
                    let made = build(&base, &pipes, &ui, Some(&reload)).and_then(|job| {
                        let to = target_for(ui.width, ui.height);
                        let (desc, x) = kicker.on(to, target_format(ui.format).unwrap()).finish_as(to, &job.snap, load).map_err(|e| format!("{e:?}"))?;
                        check(&base, &x, &job, &ui, &pipes, &desc, &crate::pvrexec::reserved(&desc)).map(|c| (x, c))
                    });
                    let text = match made {
                        Err(e) => { *no.entry(e.chars().take(50).collect()).or_default() += 1; e }
                        Ok((x, c)) => {
                            n += 1;
                            let mut h = sha2::Sha256::new();
                            for b in &x.bufs { h.update(b.va.to_le_bytes()); b.words.iter().for_each(|w| h.update(w.to_le_bytes())) }
                            for (p, w) in x.parts.iter().collect::<BTreeMap<_, _>>() { h.update(format!("{p} {w:x?}")) }
                            format!("{:x?} {c:?}", h.finalize())
                        }
                    };
                    println!("JOB {name} {o} {load} {}", text.chars().filter(|c| !c.is_whitespace()).take(60).collect::<String>());
                    all.update(text);
                }
            }
        }
    }
    println!("JOBS {n} jobs, refused {no:?}, together {:x?}", all.finalize());
    assert!(no.is_empty() && (n > 0 || g.is_empty()), "{no:?}");
}
