//! ui_census: every render pass of an iOS recording asked of `uilive::plan`, and why it says no.
//!
//!   cargo run --release --offline --features hybrid,ui --example ui_census -- RUN_DIR PROFILE.json [--since-frame 1245] [--shared] [--repeat] [--frames] [--rare] [--rows]
//!
//! RUN_DIR: a call recording with its metallibs (`m0/*.m2vr`, `blobs/`; ~/idroid-m0/run1). Guest data, never in git; this prints counts and
//! names only. PROFILE.json: a device profile of metal2vulkan (`metal2vulkan-validation/profiles`), for the pipelines' push blocks.
//!
//! `plan` stops at its first no. To see the others, the thing it names is taken out of the pass's record ([`lift`]) and `plan` asked
//! again, until it says yes: that gives the whole set of reasons of a pass. "alone": the passes whose set is that reason only.
//! With `--features levels` passes that draw into a mip level are asked of `plan` too, as iDroid with `$PVRSP/hybrid/mips/levels-reims-vgpu.diff` offers them.
//! With `--features half` those into RGBA16F too (`$PVRSP/hybrid/half/half-reims-vgpu.diff`).
//! `--whole`: the rows from event to event, iDroid's cuts taken out, asked of `uirow::row`: how many runs of passes each step of SHARED-TARGETS.md, 18, takes, and whom they wait for. Run it with SMELT_UI_CHAIN=1.
//! `--rows`: no sums, but a line for each command buffer with the order of its passes and what lies between them, and one for each pass: `pvr/sh/rows.py` reads them.
//! Not seen here: what only the phone's compile of a pipeline tells (`vcown::find_programs`, `Pipes::add`), and what needs the buffers' bytes.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;

use metal2vulkan::Budget;
use metal2vulkan::device::{Device, DeviceDescription};
use metal2vulkan::library::{FunctionConstantValue, FunctionConstantValues, Library};
use metal2vulkan::metal::{BlendFactor, BlendOperation, ColorWriteMask, DataType, PixelFormat, VertexFormat, VertexStepFunction};
use metal2vulkan::pipeline::{
    ColorAttachmentDescriptor, FunctionDescriptor, PushField, PushLoc, RenderPipelineDescriptor, SlotClass, Stage, StageSource, VertexAttributeDescriptor,
    VertexBufferLayoutDescriptor, VertexDescriptor, VertexStride,
};
use reims_vgpu_vulkan::offload::{self, PassRecord, PushFieldAt, PushFields, PushValue, RecAttachment, RecBuffer, RecCmd, RecFn, RecPipeline, RecSampler, RecTexture};
use smelt_platform::uilive::{No, plan};
use smelt_platform::uipass;

/// A value of the recording (metal2vulkan docs/REPLAY-STREAM.md).
#[derive(Clone, Debug)]
enum V {
    Nil,
    Bool(bool),
    Int(i128),
    Float(f64),
    Obj(u64),
    Text(String),
    Blob(String),
    List(Vec<V>),
    Map(Vec<(String, V)>),
}

impl V {
    fn get(&self, k: &str) -> &V {
        match self { V::Map(m) => m.iter().find(|x| x.0 == k).map_or(&V::Nil, |x| &x.1), _ => &V::Nil }
    }
    fn int(&self) -> Option<u64> {
        match self { V::Int(i) => u64::try_from(*i).ok(), V::Bool(b) => Some(*b as u64), _ => None }
    }
    fn n(&self, k: &str, or: u64) -> u64 { self.get(k).int().unwrap_or(or) }
    fn float(&self) -> f64 {
        match self { V::Float(f) => *f, V::Int(i) => *i as f64, _ => 0.0 }
    }
    fn obj(&self) -> Option<u64> { match self { V::Obj(o) => Some(*o), _ => None } }
    fn list(&self) -> &[V] { match self { V::List(l) => l, _ => &[] } }
    fn text(&self) -> &str { match self { V::Text(t) | V::Blob(t) => t, _ => "" } }
}

struct Reader<'a> { d: &'a [u8], p: usize }

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> &'a [u8] {
        self.p += n;
        &self.d[self.p - n..self.p]
    }
    fn varint(&mut self) -> u128 {
        let (mut r, mut s) = (0u128, 0);
        loop {
            let b = self.take(1)[0];
            r |= ((b & 0x7f) as u128) << s;
            if b < 0x80 { return r }
            s += 7;
        }
    }
    fn len(&mut self) -> usize { self.varint() as usize }
    fn string(&mut self) -> String {
        let n = self.len();
        String::from_utf8_lossy(self.take(n)).into_owned()
    }
    fn value(&mut self, names: &[String]) -> V {
        match self.take(1)[0] {
            0 => V::Nil,
            t @ (1 | 2) => V::Bool(t == 2),
            3 => V::Int(self.varint() as i128),
            4 => { let z = self.varint(); V::Int((z >> 1) as i128 ^ -((z & 1) as i128)) }
            5 => V::Float(f32::from_le_bytes(self.take(4).try_into().unwrap()) as f64),
            6 => V::Float(f64::from_le_bytes(self.take(8).try_into().unwrap())),
            7 => V::Obj(self.varint() as u64),
            8 => V::Int(self.varint() as i128),
            9 => V::Text(self.string()),
            10 => { let n = self.len(); self.take(n); V::Nil }
            11 => V::Blob(self.take(32).iter().map(|b| format!("{b:02x}")).collect()),
            12 => { let n = self.len(); V::List((0..n).map(|_| self.value(names)).collect()) }
            13 => { let n = self.len(); V::Map((0..n).map(|_| { let k = names[self.len() - 1].clone(); (k, self.value(names)) }).collect()) }
            t => panic!("value tag {t}"),
        }
    }
}

/// A pipeline's push block as rt's `RenderPipelineState::push_fields` gives it on the phone, from metal2vulkan's own compile; and whether a
/// sampler its shaders state themselves may read a texture's level 1 or higher; and whether its vertex function writes a point's size.
fn push_fields(dev: &Device, d: &V, libs: &mut HashMap<String, Library>, blobs: &Path, fns: [&RecFnOf; 2]) -> Result<(PushFields, bool, bool), String> {
    let mut f = |f: &RecFnOf| -> Result<FunctionDescriptor, String> {
        if !libs.contains_key(&f.library) {
            let b = std::fs::read(blobs.join(&f.library)).map_err(|_| "no library".to_string())?;
            libs.insert(f.library.clone(), Library::parse(&b).map_err(|e| format!("{e:?}"))?);
        }
        let mut x = FunctionDescriptor::new(libs[&f.library].function(&f.f.name).map_err(|e| format!("{e:?}"))?);
        let mut c = FunctionConstantValues::defaults();
        for (i, ty, b) in &f.f.constants {
            c = c.with_index(*i, FunctionConstantValue::new(DataType::try_from(*ty).map_err(|e| format!("{e:?}"))?, b.clone()));
        }
        x.constants = c;
        Ok(x)
    };
    let mut p = RenderPipelineDescriptor::new(StageSource::Function(f(fns[0])?));
    p.fragment = Some(StageSource::Function(f(fns[1])?));
    macro_rules! raw { ($t:ty, $v:expr, $k:expr) => { <$t>::try_from($v.n($k, 0) as u32).map_err(|e| format!("{e:?}"))? } }
    for c in d.get("colors").list() {
        let [i, x] = c.list() else { continue };
        if x.n("pixelFormat", 0) == 0 { continue }
        let mut q = ColorAttachmentDescriptor::new(raw!(PixelFormat, x, "pixelFormat"));
        q.blending_enabled = x.n("blendingEnabled", 0) != 0;
        (q.source_rgb_blend_factor, q.destination_rgb_blend_factor) = (raw!(BlendFactor, x, "sourceRgbBlendFactor"), raw!(BlendFactor, x, "destinationRgbBlendFactor"));
        (q.source_alpha_blend_factor, q.destination_alpha_blend_factor) = (raw!(BlendFactor, x, "sourceAlphaBlendFactor"), raw!(BlendFactor, x, "destinationAlphaBlendFactor"));
        (q.rgb_blend_operation, q.alpha_blend_operation) = (raw!(BlendOperation, x, "rgbBlendOperation"), raw!(BlendOperation, x, "alphaBlendOperation"));
        q.write_mask = raw!(ColorWriteMask, x, "writeMask");
        p.color_attachments[i.int().unwrap() as usize] = Some(q);
    }
    let vd = d.get("vertexDescriptor");
    if let V::Map(_) = vd {
        let mut o = VertexDescriptor::new();
        for l in vd.get("layouts").list() {
            let mut y = VertexBufferLayoutDescriptor::new(Some(l.n("stride", 0) as u32));
            (y.step_function, y.step_rate) = (raw!(VertexStepFunction, l, "stepFunction"), l.n("stepRate", 1) as u32);
            o.layouts.insert(l.n("bufferIndex", 0) as u32, y);
        }
        for t in vd.get("attributes").list() {
            o.attributes.insert(t.n("attributeIndex", 0) as u32, VertexAttributeDescriptor::new(raw!(VertexFormat, t, "format"), t.n("offset", 0) as u32, t.n("bufferIndex", 0) as u32));
        }
        p.vertex_descriptor = Some(o);
    }
    let r = dev.compile_render_pipeline(&p, &Budget::standard()).map_err(|e| format!("{e:?}"))?;
    let size = r.graphics.writes_point_size;
    let mut out = PushFields { bindings: r.vertex_input.bindings.iter().map(|b| (b.binding, b.buffer_index, match b.stride { VertexStride::Static(s) => Some(s), _ => None })).collect(), ..Default::default() };
    let mut levels = false;
    for q in &r.interface.push {
        let at = match q.stage { Stage::Vertex => 0, Stage::Fragment => 1, s => return Err(format!("stage {s:?}")) };
        if let Some((o, n)) = q.push_range {
            out.len = out.len.max(o + n);
            out.ranges[at] = Some((o, o + n));
        }
        for x in &q.fields {
            let (in_block, offset) = match x.loc { PushLoc::Push { offset } => (false, offset), PushLoc::ArgumentTable { offset } => (true, offset), _ => return Err("a push place".into()) };
            let value = match x.field {
                PushField::ArgumentTableAddress => { out.blocks[at] = Some((q.argument_table_size, offset)); continue }
                PushField::SlotGuestBase(s) => match s.class {
                    SlotClass::Buffer => PushValue::Buffer { slot: s.index, mask: 0 },
                    SlotClass::Texture => PushValue::Texture { slot: s.index },
                    SlotClass::Sampler => PushValue::Sampler { slot: s.index },
                },
                PushField::SlotBounds(s) => PushValue::Bounds { slot: s.index },
                PushField::ZeroAddress => PushValue::ZeroAddress,
                PushField::ConstexprSampler(c) => {
                    let s = c.constexpr_sampler(dev.profile()).map_err(|e| format!("{e:?}"))?.ok_or("a sampler without a state")?;
                    levels |= s.max_lod >= 0.5;
                    PushValue::ConstexprSampler
                }
                PushField::FetchedColor { color, .. } => PushValue::FetchedColor { color },
                PushField::TextureIntegerChannels(_) => PushValue::Other("TextureIntegerChannels"),
                PushField::BicubicTexels(_) => PushValue::Other("BicubicTexels"),
                PushField::TextureLevels(_) => PushValue::Other("TextureLevels"),
                PushField::TextureLevelBase(_) => PushValue::Other("TextureLevelBase"),
                PushField::VertexBufferStride(_) => PushValue::Other("VertexBufferStride"),
                PushField::AlphaTestReference => PushValue::Other("AlphaTestReference"),
                _ => PushValue::Other("another"),
            };
            out.fields.push(PushFieldAt { stage: at, offset, in_block, value });
        }
    }
    Ok((out, levels, size))
}

/// The size of a point its vertex function states, read from the function by our own compiler, and its constants.
fn size(library: &Path, q: &RecPipeline) -> String {
    use smelt_shaderc::ir::{Op, Output};
    let (f, none) = (&q.vertex, Vec::new());
    let formats: Vec<(u32, u32)> = q.vertex_layout.as_ref().map_or(&none, |l| &l.1).iter().map(|a| (a.0 as u32, a.1 as u32)).collect();
    let Ok(b) = std::fs::read(library) else { return " (no library)".into() };
    let sizes: Vec<String> = match smelt_shaderc::vertex::air_func(&b, &f.name, &f.constants, &formats, None) {
        Ok((g, _)) => g.insts.iter().filter_map(|i| match &i.op { Op::Output { output: Output::PointSize, val, .. } => Some(format!("{:x?}", g.insts[*val as usize].op)), _ => None }).collect(),
        Err(_) => vec!["not read".into()],
    };
    format!(" {sizes:?}, constants {:?}", f.constants)
}

#[derive(Clone, Default)]
struct RecFnOf { library: String, f: Arc<RecFn> }

/// The recording's objects, as far as a pass names them.
#[derive(Default)]
struct World {
    /// By command buffer, in the order they began: `p7` a render pass (by [`Pass::began`]), `event`, `blit`, `compute`.
    order: Vec<(u64, Vec<String>)>,
    encoders: usize,
    libraries: HashMap<u64, String>,
    functions: HashMap<u64, RecFnOf>,
    pipelines: HashMap<u64, Arc<RecPipeline>>,
    /// Those whose own samplers may read levels.
    levels: HashSet<u64>,
    /// What a point drawn with it is.
    points: HashMap<u64, String>,
    /// A view -> the texture it is of.
    views: HashMap<u64, u64>,
    /// A view -> that texture's level its first one is, where it is another than 0.
    first: HashMap<u64, u64>,
    /// A command buffer that iDroid cut -> the one it goes on in.
    goes_on: HashMap<u64, u64>,
    /// Why metal2vulkan gave no push block, by pipeline.
    without: BTreeMap<String, usize>,
    descriptors: HashMap<u64, V>,
    textures: HashMap<u64, RecTexture>,
    /// Those over an IOSurface, and views of them.
    surfaces: HashSet<u64>,
    buffers: HashMap<u64, u64>,
    samplers: HashMap<u64, ([u64; 3], RecSampler)>,
    /// Depth states that test or write.
    depth: HashMap<u64, bool>,
    states: HashMap<u64, offload::RecDepthState>,
    /// The same in words, and how often what of depth and stencil was seen.
    depth_words: HashMap<u64, String>,
    notes: std::cell::RefCell<BTreeMap<String, usize>>,
    passes: HashMap<u64, Vec<(u64, V)>>,
    /// The render size a pass descriptor states, 0 for none.
    stated: HashMap<u64, (u64, u64)>,
    /// What a texture's texels lie in: itself, or the texture it is a view of.
    root: HashMap<u64, u64>,
    /// The call that made a root.
    maker: HashMap<u64, String>,
    /// The commands that wrote a root so far, and the last one's kind.
    writes: HashMap<u64, (u64, &'static str)>,
    /// Buffers in blocks, and textures over buffers: the block (or the buffer itself) and the bytes.
    placed: HashMap<u64, (u64, u64)>,
    over: HashMap<u64, (u64, u64, u64)>,
    /// A block's 4 KiB pages as the CPU last left them, each by a number of its content.
    pages: HashMap<u64, BTreeMap<u64, u64>>,
}

impl World {
    /// What tells one content of `t`'s texels from another: for a texture over a buffer the pages under it, for any other its writes.
    fn content(&self, t: u64) -> (u64, &'static str) {
        use std::hash::{Hash, Hasher};
        let root = self.root.get(&t).copied().unwrap_or(t);
        let Some(&(block, start, end)) = self.over.get(&root) else { return self.writes.get(&root).copied().unwrap_or((0, "never written")) };
        let mut h = std::hash::DefaultHasher::new();
        if let Some(p) = self.pages.get(&block) { p.range(start & !0xfff..end).for_each(|x| x.hash(&mut h)) }
        self.writes.get(&root).hash(&mut h);
        (h.finish(), "the CPU")
    }

    fn wrote(&mut self, t: u64, how: &'static str) {
        let root = self.root.get(&t).copied().unwrap_or(t);
        let w = self.writes.entry(root).or_default();
        *w = (w.0 + 1, how);
    }
}

fn texture(d: &V) -> RecTexture {
    let mut t = RecTexture::default();
    (t.texture_type, t.pixel_format, t.width, t.height) = (d.n("textureType", 2), d.n("pixelFormat", 0), d.n("width", 0), d.n("height", 0));
    (t.depth, t.mipmap_level_count, t.sample_count, t.array_length, t.usage) = (d.n("depth", 1), d.n("mipmapLevelCount", 1), d.n("sampleCount", 1), d.n("arrayLength", 1), d.n("usage", 0));
    t
}

struct Pass {
    frame: u64,
    rec: PassRecord,
    depth: bool,
    /// The offload hook never hands this pass over: what colour 0 is.
    hidden: Option<&'static str>,
    /// Each texture's writes before the pass ([`World::writes`]).
    writes: HashMap<u64, (u64, &'static str)>,
    /// Its number among all encoders of the recording, in the order they began.
    began: usize,
}

/// Every render pass of the recording, as the offload hook records one.
fn passes(dir: &Path, dev: &Device) -> (World, Vec<Pass>) {
    let mut files: Vec<_> = std::fs::read_dir(dir.join("m0")).unwrap().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "m2vr")).collect();
    files.sort();
    let mut w = World::default();
    let (mut names, mut frame, mut out) = (Vec::new(), 0, Vec::new());
    let mut open: HashMap<u64, Pass> = HashMap::new();
    // The blocks written since the last commit, and the first pass encoded since.
    let (mut late, mut since): (Vec<u64>, usize) = (vec![], 0);
    let (mut libs, mut made): (_, HashMap<String, Option<(PushFields, bool, bool)>>) = (HashMap::new(), HashMap::new());
    for f in files {
        let data = std::fs::read(&f).unwrap();
        assert_eq!(&data[..8], b"M2VRSTRM");
        let mut r = Reader { d: &data, p: 16 };
        while r.p < data.len() {
            let (kind, n) = (r.take(1)[0], r.len());
            if r.p + n > data.len() { eprintln!("{}: cut short", f.display()); break }
            let mut p = Reader { d: r.take(n), p: 0 };
            match kind { 1 => { names.push(String::from_utf8_lossy(p.d).into_owned()); continue } 3 => {} _ => continue }
            let sel = names[p.len() - 1].clone();
            let (on, made_id) = (p.varint() as u64, p.varint() as u64);
            let n = p.len();
            if sel == "m2v.write" {
                // Pairs of a page's offset and its content's hash. They come at the commit, after the passes that read them.
                for _ in 0..n / 2 {
                    let (V::Int(at), V::Blob(what)) = (p.value(&names), p.value(&names)) else { break };
                    w.pages.entry(on).or_default().insert(at as u64, u64::from_str_radix(&what[..16], 16).unwrap());
                }
                late.push(on);
                continue
            }
            let a: Vec<V> = (0..n).map(|_| p.value(&names)).collect();
            if let Some(e) = open.get_mut(&on) {
                if sel == "endEncoding" {
                    let mut e = open.remove(&on).unwrap();
                    e.writes = e.rec.textures.keys().map(|t| (*t, w.content(*t))).collect();
                    for c in &e.rec.colors { w.wrote(c.texture & 0xffff_ffff, "a pass") }
                    out.push(e);
                } else { command(&mut e.rec, &w, &sel, &a) }
                continue;
            }
            if sel == "commit" {
                for e in out[since..].iter_mut() {
                    let fresh = e.writes.keys().filter(|t| w.root.get(t).and_then(|r| w.over.get(r)).is_some_and(|o| late.contains(&o.0))).copied().collect::<Vec<_>>();
                    fresh.into_iter().for_each(|t| { e.writes.insert(t, w.content(t)); });
                }
                (late, since) = (vec![], out.len());
            }
            let what = match sel.as_str() {
                "renderCommandEncoderWithDescriptor:" => { w.encoders += 1; Some(format!("p{}", w.encoders - 1)) }
                s if s.starts_with("encodeWaitForEvent") || s.starts_with("encodeSignalEvent") => Some("event".into()),
                s if s.starts_with("blitCommandEncoder") => Some("blit".into()),
                s if s.starts_with("computeCommandEncoder") => Some("compute".into()),
                _ => None,
            };
            if sel == "m2v.split" { w.goes_on.insert(on, made_id); }
            if let Some(what) = what {
                match w.order.iter_mut().rev().take(64).find(|x| x.0 == on) { Some(x) => x.1.push(what), None => w.order.push((on, vec![what])) }
            }
            match sel.as_str() {
                "m2v.present" => frame += 1,
                "newLibraryWithData:error:" => { w.libraries.insert(made_id, a[0].text().into()); }
                "newFunctionWithName:constantValues:error:" | "newFunctionWithName:" => {
                    let constants = a.get(1).map_or(&[][..], |c| c.list()).iter().map(|c| {
                        let ty = c.n("dataType", 0) as u32;
                        // The recording pads every value: MTLDataType's vectors of 1 to 4 components, in runs of four codes.
                        let size = match ty { 3..=6 => 4 * (ty as usize - 2), 29..=36 => 4 * ((ty as usize - 29) % 4 + 1), 16..=19 => 2 * (ty as usize - 15), 37..=44 => 2 * ((ty as usize - 37) % 4 + 1),
                            45..=56 => (ty as usize - 45) % 4 + 1, _ => usize::MAX };
                        (c.n("index", 0) as u32, ty, c.get("value").list().iter().take(size).map(|b| b.int().unwrap() as u8).collect())
                    }).collect();
                    w.functions.insert(made_id, RecFnOf { library: w.libraries.get(&on).cloned().unwrap_or_default(),
                        f: Arc::new(RecFn { library_hash: None, name: a[0].text().into(), constants }) });
                }
                "newRenderPipelineStateWithDescriptor:error:" => {
                    let d = &a[0];
                    let of = |k: &str| d.get(k).obj().and_then(|o| w.functions.get(&o).cloned());
                    let (v, fr) = (of("vertex").unwrap_or_default(), of("fragment"));
                    let mut q = RecPipeline { vertex: v.f.clone(), fragment: fr.as_ref().map(|f| f.f.clone()), ..Default::default() };
                    for c in d.get("colors").list() {
                        let (i, x) = (c.list()[0].int().unwrap(), &c.list()[1]);
                        if x.n("pixelFormat", 0) == 0 { continue }
                        q.colors.push((i, x.n("pixelFormat", 0)));
                        q.write_masks.push((i, x.n("writeMask", 15)));
                        if x.n("blendingEnabled", 0) != 0 {
                            let k = ["sourceRgbBlendFactor", "destinationRgbBlendFactor", "rgbBlendOperation", "sourceAlphaBlendFactor", "destinationAlphaBlendFactor", "alphaBlendOperation", "writeMask"];
                            q.blends.push((i, k.map(|k| x.n(k, 0))));
                        }
                    }
                    (q.raster_sample_count, q.depth_pixel_format, q.stencil_pixel_format) = (d.n("rasterSampleCount", 1), d.n("depthPixelFormat", 0), d.n("stencilPixelFormat", 0));
                    let vd = d.get("vertexDescriptor");
                    q.steps = vd.get("layouts").list().iter().map(|l| (l.n("bufferIndex", 0), l.n("stepFunction", 1), l.n("stepRate", 1))).collect();
                    if let V::Map(_) = vd {
                        q.vertex_layout = Some((vd.get("layouts").list().iter().map(|l| (l.n("bufferIndex", 0), l.n("stride", 0))).collect(),
                            vd.get("attributes").list().iter().map(|t| (t.n("attributeIndex", 0), t.n("format", 0), t.n("offset", 0), t.n("bufferIndex", 0))).collect()));
                    }
                    if let Some(fr) = fr {
                        let key = format!("{} {} {:?} {:?} {:?} {:?} {:?} {:?}", v.library, fr.library, q.vertex, q.fragment, q.colors, q.blends, q.write_masks, (&q.vertex_layout, &q.steps));
                        let made = made.entry(key).or_insert_with(|| push_fields(dev, d, &mut libs, &dir.join("blobs"), [&v, &fr]).map_err(|e| {
                            *w.without.entry(format!("{}+{}: {}", v.f.name, fr.f.name, e.chars().take(110).collect::<String>())).or_default() += 1;
                        }).ok());
                        if made.as_ref().is_some_and(|m| m.1) { w.levels.insert(made_id); }
                        // Metal draws points without a size only under the point class (1); else nothing.
                        w.points.insert(made_id, format!("topology class {}, {}", d.n("inputPrimitiveTopology", 0), made.as_ref().map_or("not compiled", |m| if m.2 { "writes a size" } else { "no size" }).to_string() + &size(&dir.join("blobs").join(&v.library), &q)));
                        q.push = made.as_ref().map(|m| m.0.clone());
                    }
                    w.pipelines.insert(made_id, Arc::new(q));
                }
                "m2v.textureDescriptor" => { w.descriptors.insert(made_id, a[0].clone()); }
                s if s.starts_with("newTextureWithDescriptor:") || s.starts_with("newLinearTextureWithDescriptor:") => {
                    // On a heap or a buffer the descriptor is the first argument too; one of another place names it by its receiver.
                    if let Some(d) = [a[0].obj(), Some(on)].into_iter().flatten().find_map(|o| w.descriptors.get(&o)) {
                        w.textures.insert(made_id, texture(d));
                        w.root.insert(made_id, made_id);
                        w.maker.insert(made_id, s.to_string());
                        if s.contains("offset:bytesPerRow:") {
                            let (block, at) = w.placed.get(&on).copied().unwrap_or((on, 0));
                            let start = at + a[1].int().unwrap();
                            w.over.insert(made_id, (block, start, start + a[2].int().unwrap() * w.textures[&made_id].height));
                        }
                        if s.contains("iosurface:") { w.surfaces.insert(made_id); }
                    }
                }
                s if s.starts_with("newTextureViewWithPixelFormat:") => if let Some(base) = w.textures.get(&on) {
                    let of = *w.views.get(&on).unwrap_or(&on);
                    w.views.insert(made_id, of);
                    let mut t = base.clone();
                    t.pixel_format = a[0].int().unwrap();
                    let mut first = w.first.get(&on).copied().unwrap_or(0);
                    if s.contains("levels:slices:") {
                        let of = |v: &V| (v.n("location", 0), v.n("length", 1));
                        let (l, s) = (of(&a[2]), of(&a[3]));
                        first += l.0;
                        t.texture_type = a[1].int().unwrap();
                        (t.width, t.height, t.mipmap_level_count) = ((t.width >> l.0).max(1), (t.height >> l.0).max(1), l.1);
                        t.array_length = if t.texture_type == 2 { 1 } else { s.1 };
                    }
                    if first > 0 { w.first.insert(made_id, first); }
                    w.textures.insert(made_id, t);
                    w.root.insert(made_id, w.root.get(&on).copied().unwrap_or(on));
                    if w.surfaces.contains(&on) { w.surfaces.insert(made_id); }
                },
                "newBufferWithLength:options:" => { w.buffers.insert(made_id, a[0].int().unwrap()); }
                "newBufferWithDescriptor:" => { w.buffers.insert(made_id, a[0].n("length", 0)); }
                "m2v.newBufferInBlock:offset:length:options:" => {
                    w.buffers.insert(made_id, a[2].int().unwrap());
                    w.placed.insert(made_id, (a[0].obj().unwrap(), a[1].int().unwrap()));
                }
                "newSamplerStateWithDescriptor:" => {
                    let d = &a[0];
                    let s = RecSampler { address: [d.n("sAddressMode", 0), d.n("tAddressMode", 0), d.n("rAddressMode", 0)], border_color: d.n("borderColor", 0), normalized: d.n("normalizedCoordinates", 1) != 0,
                        lod: ["lodMinClamp", "lodMaxClamp", "lodBias"].map(|k| (d.get(k).float() as f32).to_bits()), lod_average: d.n("lodAverage", 0) != 0, max_anisotropy: d.n("maxAnisotropy", 1) as u32,
                        compare: d.n("compareFunction", 0), reduction: d.n("reductionMode", 0), element: 1, word: 0 };
                    w.samplers.insert(made_id, (["minFilter", "magFilter", "mipFilter"].map(|k| d.n(k, 0)), s));
                }
                "newDepthStencilStateWithDescriptor:" => {
                    let d = &a[0];
                    let face = |f: &V| f.n("stencilCompareFunction", 7) == 7 && f.n("depthStencilPassOperation", 0) == 0 && f.n("depthFailureOperation", 0) == 0 && f.n("stencilFailureOperation", 0) == 0;
                    let words = |f: &V| format!("compare {} pass {} depth-fail {} fail {} masks {:x} {:x}", f.n("stencilCompareFunction", 7), f.n("depthStencilPassOperation", 0), f.n("depthFailureOperation", 0),
                        f.n("stencilFailureOperation", 0), f.n("readMask", 0xffff_ffff), f.n("writeMask", 0xffff_ffff));
                    w.depth_words.insert(made_id, format!("depth compare {} write {}; front {}; back {}", d.n("depthCompareFunction", 7), d.n("depthWriteEnabled", 0), words(d.get("front")), words(d.get("back"))));
                    let face = |f: &V| ["stencilCompareFunction", "stencilFailureOperation", "depthFailureOperation", "depthStencilPassOperation", "readMask", "writeMask"]
                        .map(|k| f.n(k, if k == "stencilCompareFunction" { 7 } else if k.ends_with("Mask") { 0xffff_ffff } else { 0 }) as u32);
                    w.states.insert(made_id, offload::RecDepthState { compare: d.n("depthCompareFunction", 7), write: d.n("depthWriteEnabled", 0) != 0, faces: [face(d.get("front")), face(d.get("back"))] });
                    let face = |f: &V| f.n("stencilCompareFunction", 7) == 7 && f.n("depthStencilPassOperation", 0) == 0 && f.n("depthFailureOperation", 0) == 0 && f.n("stencilFailureOperation", 0) == 0;
                    w.depth.insert(made_id, d.n("depthCompareFunction", 7) != 7 || d.n("depthWriteEnabled", 0) != 0 || !face(d.get("front")) || !face(d.get("back")));
                }
                "MTLRenderPassDescriptor.new" | "MTLRenderPassDescriptor.renderPassDescriptor" => { w.passes.insert(made_id, vec![]); }
                "m2v.setPass" => { w.stated.insert(on, (a[0].n("renderTargetWidth", 0) as u64, a[0].n("renderTargetHeight", 0) as u64)); }
                "m2v.setColorAttachment" => if let Some(p) = w.passes.get_mut(&on) {
                    let i = a[0].int().unwrap();
                    p.retain(|x| x.0 != i);
                    p.push((i, a[1].clone()));
                },
                "m2v.setDepthAttachment" | "m2v.setStencilAttachment" => if let Some(p) = w.passes.get_mut(&on) {
                    let i = if sel == "m2v.setDepthAttachment" { 99 } else { 98 };
                    p.retain(|x| x.0 != i);
                    p.push((i, a[0].clone()));
                },
                "renderCommandEncoderWithDescriptor:" => {
                    let mut rec = PassRecord::default();
                    let d = &w.passes[&a[0].obj().unwrap()];
                    for c in d.iter().filter(|c| c.0 >= 98) {
                        let c = &c.1;
                        *w.notes.borrow_mut().entry(format!("attachment: load {} store {} clear depth {} stencil {}", c.n("loadAction", 0), c.n("storeAction", 0), c.get("clearDepth").float(), c.n("clearStencil", 0))).or_default() += 1;
                    }
                    let mut other = |i: u64, clear: &dyn Fn(&V) -> u64| {
                        let c = &d.iter().find(|c| c.0 == i)?.1;
                        let t = c.get("texture").obj()?;
                        rec.textures.insert(t, w.textures.get(&t)?.clone());
                        Some(offload::RecDepth { texture: t, level: c.n("level", 0), slice: c.n("slice", 0), load: c.n("loadAction", 0), store: c.n("storeAction", 0), clear: clear(c) })
                    };
                    let depth = (other(99, &|c| c.get("clearDepth").float().to_bits()), other(98, &|c| c.n("clearStencil", 0)));
                    (rec.depth, rec.stencil) = depth;
                    let mut hidden = None;
                    for (i, c) in d.iter().filter(|c| c.0 < 98) {
                        let Some(t) = c.get("texture").obj() else { continue };
                        let Some(mut x) = w.textures.get(&t).cloned() else { continue };
                        // The hook leaves such an attachment out of the record. Here it is a texture of its own, of the level's size.
                        let level = c.n("level", 0);
                        // With the change the feature stands for it offers colour 0 at any level.
                        #[cfg(feature = "levels")]
                        let level = if *i == 0 && c.n("slice", 0) == 0 { rec.level = level as u32; 0 } else { level };
                        let t = if level != 0 || c.n("slice", 0) != 0 {
                            if *i == 0 { hidden = Some("a level") }
                            (x.width, x.height, x.mipmap_level_count) = ((x.width >> level).max(1), (x.height >> level).max(1), 1);
                            1 << 40 | level << 32 | t
                        } else { t };
                        rec.textures.insert(t, x);
                        let k = c.get("clearColor");
                        rec.colors.push(RecAttachment { index: *i, texture: t, load: c.n("loadAction", 0), store: c.n("storeAction", 0),
                            clear: ["red", "green", "blue", "alpha"].map(|x| k.get(x).float().to_bits()) });
                    }
                    if let (Some(c), Some(&(sw, sh))) = (rec.colors.iter().find(|c| c.index == 0), w.stated.get(&a[0].obj().unwrap())) && let Some(t) = rec.textures.get(&c.texture) {
                        let (tw, th) = ((t.width >> rec.level).max(1), (t.height >> rec.level).max(1));
                        #[cfg(feature = "turn")]
                        if (sw != 0 && sw < tw) || (sh != 0 && sh < th) {
                            // As iDroid's `offload::part` tells it.
                            let of = |stated: u64, whole: u64| if stated == 0 { whole } else { stated.min(whole) };
                            rec.part = Some((of(sw, tw), of(sh, th)));
                        }
                        if (sw != 0 && sw < tw) || (sh != 0 && sh < th) { *w.notes.borrow_mut().entry(format!("renders a part of its target: format {} load {} levels {}", t.pixel_format, c.load, t.mipmap_level_count)).or_default() += 1 }
                    }
                    // rt_platform/command.rs `offer_pass`: colour 0 at level 0, slice 0, of a format `offload::bytes_per_pixel` knows.
                    if let Some(c) = rec.colors.iter().find(|c| c.index == 0) && !rec.textures.get(&c.texture).is_some_and(|t| offload::bytes_per_pixel(t.pixel_format).is_some() || cfg!(feature = "half") && t.pixel_format == 115) {
                        hidden = hidden.or(Some("a format"));
                    }
                    open.insert(made_id, Pass { frame, rec, depth: d.iter().any(|c| c.0 >= 98), hidden, writes: HashMap::new(), began: w.encoders - 1 });
                }
                s if s.starts_with("copyFrom") && s.contains(":toTexture:") => {
                    let at = s.split(':').position(|x| x == "toTexture").unwrap();
                    if let Some(t) = a[at].obj() { w.wrote(t, if s.starts_with("copyFromBuffer") { "an upload" } else { "a blit" }) }
                }
                "generateMipmapsForTexture:" => if let Some(t) = a[0].obj() { w.wrote(t, "a blit") },
                // A kernel's: written if its usage lets it be.
                "setTexture:atIndex:" => if let Some(t) = a[0].obj() && w.textures.get(&t).is_some_and(|t| t.usage & 2 != 0) { w.wrote(t, "a kernel") },
                _ => {}
            }
        }
    }
    (w, out)
}

fn leak(s: &str) -> &'static str {
    static ALL: std::sync::Mutex<BTreeSet<&'static str>> = std::sync::Mutex::new(BTreeSet::new());
    let mut all = ALL.lock().unwrap();
    if let Some(x) = all.get(s) { return x }
    let x = Box::leak(s.to_owned().into_boxed_str());
    all.insert(x);
    x
}

/// As `offload_rec::note` records it.
fn command(rec: &mut PassRecord, w: &World, sel: &str, a: &[V]) {
    let n = |i: usize| a[i].int().unwrap();
    let mut buffer = |v: &V| { let id = v.obj()?; let len = *w.buffers.get(&id)?; rec.buffers.entry(id).or_insert_with(|| RecBuffer::new(len, || None)); Some(id) };
    if sel.starts_with("setStencil") || sel == "setDepthStencilState:" {
        let what = if sel == "setDepthStencilState:" { a[0].obj().and_then(|d| w.depth_words.get(&d)).cloned().unwrap_or("nil".into()) } else { format!("{:?}", a.iter().map(|x| x.int()).collect::<Vec<_>>()) };
        *w.notes.borrow_mut().entry(format!("{sel} {what}")).or_default() += 1;
    }
    // `offload_rec::note` keeps what a state asks, and the reference values, by the command's place.
    let at = rec.cmds.len();
    if sel == "setDepthStencilState:" {
        let none = offload::RecDepthState { compare: 7, write: false, faces: [[7, 0, 0, 0, !0, !0]; 2] };
        rec.depth_states.insert(at, a[0].obj().and_then(|d| w.states.get(&d)).copied().unwrap_or(none));
    }
    if sel == "setStencilReferenceValue:" { rec.stencil_references.insert(at, [n(0) as u32; 2]); }
    if sel == "setStencilFrontReferenceValue:backReferenceValue:" { rec.stencil_references.insert(at, [n(0) as u32, n(1) as u32]); }
    let c = match sel {
        "release" | "retain" | "setLabel:" => return,
        "setRenderPipelineState:" => {
            let id = a[0].obj().filter(|id| w.pipelines.contains_key(id));
            if let Some(id) = id { rec.pipelines.entry(id).or_insert_with(|| w.pipelines[&id].clone()); }
            RecCmd::Pipeline(id)
        }
        "setVertexBuffer:offset:atIndex:" if a[0].obj().is_some() => RecCmd::VertexBuffer { buffer: buffer(&a[0]).unwrap_or(0), offset: n(1), index: n(2) },
        "setFragmentBuffer:offset:atIndex:" if a[0].obj().is_some() => RecCmd::FragmentBuffer { buffer: buffer(&a[0]).unwrap_or(0), offset: n(1), index: n(2) },
        "setVertexBufferOffset:atIndex:" => RecCmd::VertexBufferOffset { offset: n(0), index: n(1) },
        "setFragmentBufferOffset:atIndex:" => RecCmd::FragmentBufferOffset { offset: n(0), index: n(1) },
        "setFragmentTexture:atIndex:" => {
            let t = a[0].obj();
            if let Some(x) = t.and_then(|t| w.textures.get(&t)) { rec.textures.insert(t.unwrap(), x.clone()); }
            RecCmd::FragmentTexture { texture: t, index: n(1) }
        }
        "setFragmentSamplerStates:withRange:" => {
            for (k, s) in a[0].list().iter().enumerate() {
                let s = s.obj().and_then(|s| w.samplers.get(&s));
                rec.cmds.push(RecCmd::FragmentSampler { filters: s.map(|s| s.0), index: a[1].n("location", 0) + k as u64, sampler: s.map(|s| s.1) });
            }
            return;
        }
        "setViewport:" => RecCmd::Viewport(["originX", "originY", "width", "height", "znear", "zfar"].map(|k| a[0].get(k).float().to_bits())),
        "setScissorRect:" => RecCmd::Scissor(["x", "y", "width", "height"].map(|k| a[0].n(k, 0))),
        "setCullMode:" => RecCmd::CullMode(n(0)),
        "setFrontFacingWinding:" => RecCmd::FrontFacing(n(0)),
        "setDepthStencilState:" => RecCmd::DepthStencil { disabled: !a[0].obj().and_then(|d| w.depth.get(&d)).copied().unwrap_or(false) },
        "drawPrimitives:vertexStart:vertexCount:" => RecCmd::Draw { primitive: n(0), start: n(1), count: n(2) },
        "drawPrimitives:vertexStart:vertexCount:instanceCount:" => RecCmd::DrawInstanced { primitive: n(0), start: n(1), count: n(2), instances: n(3) },
        "drawIndexedPrimitives:indexCount:indexType:indexBuffer:indexBufferOffset:" =>
            RecCmd::DrawIndexed { primitive: n(0), count: n(1), index_type: n(2), buffer: buffer(&a[3]).unwrap_or(0), offset: n(4) },
        "drawIndexedPrimitives:indexCount:indexType:indexBuffer:indexBufferOffset:instanceCount:" =>
            RecCmd::DrawIndexedInstanced { primitive: n(0), count: n(1), index_type: n(2), buffer: buffer(&a[3]).unwrap_or(0), offset: n(4), instances: n(5) },
        s => RecCmd::Other(leak(s)),
    };
    rec.cmds.push(c);
}

/// The reason as counted: its class, with what tells two of one class apart; pipeline names left out.
fn reason(no: &No) -> String {
    let d = no.1.rsplit_once(": ").map_or(no.1.as_str(), |x| x.1);
    match no.0.as_str() {
        "ui-attachments" | "ui-store" | "ui-clear-colour" | "ui-depth" | "ui-cull" | "ui-vertex-step" | "ui-primitive" | "ui-pipeline" | "ui-push" | "ui-texture-type" | "ui-texture" => format!("{}: {d}", no.0),
        "ui-size" if d.contains("reads") => "ui-size: bytes read".into(),
        c => c.into(),
    }
}

/// Takes what `no` names out of the record. False: nothing here can.
fn lift(r: &mut PassRecord, no: &No) -> bool {
    const SPARE: u64 = u64::MAX;
    let pipes = |r: &mut PassRecord, f: &dyn Fn(&mut RecPipeline)| r.pipelines.values_mut().for_each(|p| f(Arc::make_mut(p)));
    let push = |r: &mut PassRecord, f: &dyn Fn(&mut PushFields)| pipes(r, &|p| if let Some(x) = &mut p.push { f(x) });
    let class = no.0.split(':').next().unwrap();
    // Colour 0 gets a number of its own: the pass may sample the same texture.
    let c0 = |r: &mut PassRecord, f: &dyn Fn(&mut RecTexture)| if let Some(t) = r.colors.iter().find(|c| c.index == 0).map(|c| c.texture) { f(r.textures.get_mut(&t).unwrap()) };
    match class {
        "ui-target-format" => {
            c0(r, &|t| t.pixel_format = 80);
            pipes(r, &|p| if let Some(c) = p.colors.iter_mut().find(|c| c.0 == 0) { c.1 = 80 });
        }
        "ui-attachments" => {
            if !r.colors.iter().any(|c| c.index == 0) || r.colors.iter().any(|c| !r.textures.contains_key(&c.texture)) { return false }
            r.colors.retain(|c| c.index == 0);
            pipes(r, &|p| p.colors = vec![(0, 80)]);
        }
        "ui-samples" => { c0(r, &|t| (t.texture_type, t.sample_count) = (2, 1)); pipes(r, &|p| p.raster_sample_count = 1); }
        "ui-size" if no.1.contains("reads") => return false,
        "ui-size" => {
            c0(r, &|t| (t.width, t.height) = (780, 1740));
            r.cmds.retain(|c| !matches!(c, RecCmd::Viewport(_) | RecCmd::Scissor(_)));
        }
        "ui-store" => r.colors.iter_mut().for_each(|c| c.store = (c.index == 0) as u64),
        "ui-load" => r.colors.iter_mut().filter(|c| c.index != 0).for_each(|c| c.load = 0),
        "ui-clear-colour" => r.colors.iter_mut().for_each(|c| c.clear = [0; 4]),
        "ui-depth" | "ui-depth-store" | "ui-stencil-undefined" | "ui-stencil-faces" => {
            pipes(r, &|p| (p.depth_pixel_format, p.stencil_pixel_format) = (0, 0));
            (r.depth, r.stencil) = (None, None);
        }
        "ui-vertex-step" => pipes(r, &|p| p.steps.iter_mut().for_each(|s| (s.1, s.2) = (1, 1))),
        "ui-push" => pipes(r, &|p| {
            let x = p.push.get_or_insert_default();
            x.blocks = [None; 2];
            x.fields.retain(|f| !f.in_block && !matches!(f.value, PushValue::Other(_)));
        }),
        "ui-vertex-texture" => push(r, &|x| x.fields.retain(|f| f.stage == 1 || !matches!(f.value, PushValue::Texture { .. } | PushValue::Sampler { .. }))),
        "ui-vertex" => push(r, &|x| x.bindings.iter_mut().for_each(|b| b.2 = b.2.or(Some(16)))),
        "ui-command" => { let s = no.0["ui-command:".len()..].to_owned(); r.cmds.retain(|c| !matches!(c, RecCmd::Other(x) if *x == s)) }
        "ui-primitive" => r.cmds.iter_mut().for_each(|c| match c {
            RecCmd::Draw { primitive, .. } | RecCmd::DrawInstanced { primitive, .. } | RecCmd::DrawIndexed { primitive, .. } | RecCmd::DrawIndexedInstanced { primitive, .. } => *primitive = 3,
            _ => {}
        }),
        "ui-instances" => r.cmds.iter_mut().for_each(|c| if let RecCmd::DrawInstanced { instances, .. } | RecCmd::DrawIndexedInstanced { instances, .. } = c { *instances = 1 }),
        "ui-cull" => r.cmds.retain(|c| !matches!(c, RecCmd::CullMode(_) | RecCmd::FrontFacing(_))),
        "ui-viewport" => r.cmds.retain(|c| !matches!(c, RecCmd::Viewport(_))),
        "ui-texture-type" => r.textures.values_mut().for_each(|t| (t.texture_type, t.sample_count, t.depth, t.array_length) = (2, 1, 1, 1)),
        "ui-texture-format" => {
            let f: u64 = no.0["ui-texture-format:".len()..].parse().unwrap();
            r.textures.values_mut().filter(|t| t.pixel_format == f).for_each(|t| t.pixel_format = 80);
        }
        "ui-mipmaps" => r.textures.values_mut().for_each(|t| t.mipmap_level_count = 1),
        "ui-texture" | "ui-buffer" | "ui-sampler" => {
            // Something of the kind at every slot nothing is bound at, and in place of what cannot be.
            if r.textures.contains_key(&SPARE) && class == "ui-texture" || r.buffers.contains_key(&SPARE) && class == "ui-buffer" { return false }
            let mut t = RecTexture::default();
            (t.texture_type, t.pixel_format, t.width, t.height, t.depth, t.mipmap_level_count, t.sample_count, t.array_length) = (2, 80, 8, 8, 1, 1, 1, 1);
            let own: Vec<u64> = r.colors.iter().map(|c| c.texture).collect();
            let known: BTreeSet<u64> = r.textures.keys().copied().collect();
            r.textures.insert(SPARE, t);
            r.buffers.insert(SPARE, RecBuffer::new(1 << 16, || None));
            let sampler = RecSampler { element: 1, ..Default::default() };
            for c in &mut r.cmds {
                match c {
                    RecCmd::FragmentTexture { texture, .. } if texture.is_none_or(|t| own.contains(&t) || !known.contains(&t)) => *texture = Some(SPARE),
                    RecCmd::FragmentSampler { filters, sampler: s, .. } if s.is_none() => (*filters, *s) = (Some([0; 3]), Some(sampler)),
                    RecCmd::VertexBuffer { buffer, offset, .. } | RecCmd::FragmentBuffer { buffer, offset, .. } if class == "ui-buffer" => (*buffer, *offset) = (SPARE, 0),
                    _ => {}
                }
            }
            let all = (0..32).flat_map(|index| [RecCmd::VertexBuffer { buffer: SPARE, offset: 0, index }, RecCmd::FragmentBuffer { buffer: SPARE, offset: 0, index },
                RecCmd::FragmentTexture { texture: Some(SPARE), index }, RecCmd::FragmentSampler { filters: Some([0; 3]), index, sampler: Some(sampler) }]);
            let rest = std::mem::take(&mut r.cmds);
            r.cmds = all.chain(rest).collect();
        }
        _ => return false,
    }
    true
}

/// Of the passes `plan` takes as they are: whose pictures iDroid would keep in shared memory (`SMELT_SHARED_IMAGES=1`), and why others not.
/// iDroid asks for it for colour targets and IOSurfaces alone (reims `texture.rs`), and refuses by format, levels and type (rt `shared.rs`).
fn shared(w: &World, all: &[Pass], used: &[&Pass], sampled: smelt_platform::uilive::Sampled) {
    let why = |id: u64, t: &RecTexture| -> Option<String> {
        if t.usage & 4 == 0 && !w.surfaces.contains(&id) { return Some(format!("no colour target, so never asked for: format {}{}", t.pixel_format, if t.mipmap_level_count > 1 { ", levels" } else { "" })) }
        if t.mipmap_level_count > 1 { return Some("levels".into()) }
        if ![70, 80, 115].contains(&t.pixel_format) { return Some(format!("format {}", t.pixel_format)) }
        (t.texture_type != 2 || t.sample_count > 1 || t.array_length > 1).then(|| format!("type {}", t.texture_type))
    };
    // What the hook offers at all (`offload::bytes_per_pixel`), boot and all: by colour 0, and how many of those `plan` takes.
    let mut offered: BTreeMap<String, (usize, usize)> = Default::default();
    for p in all {
        let Some(t) = p.rec.colors.iter().find(|c| c.index == 0).and_then(|c| Some((c.texture, p.rec.textures.get(&c.texture)?))) else { continue };
        if [70, 71, 80, 81].contains(&t.1.pixel_format) {
            let e = offered.entry(why(t.0, t.1).map_or("shared".into(), |w| format!("{w}: format {} levels {}", t.1.pixel_format, t.1.mipmap_level_count))).or_default();
            *e = (e.0 + 1, e.1 + plan(&p.rec, sampled).is_ok() as usize);
        }
    }
    println!("-- colour 0 of every pass the hook offers, the boot's too: passes, of them taken by plan");
    for (k, (n, t)) in &offered { println!("{n:6} {t:6} {k}") }
    let (mut n, mut target, mut sources, mut whole, mut none) = (0, 0, 0, 0, 0);
    let (mut of, mut alone, mut sizes, mut targets): (BTreeMap<String, usize>, BTreeMap<String, usize>, BTreeMap<(u64, u64), usize>, BTreeMap<(u64, u64), usize>) = Default::default();
    for p in used.iter().filter(|p| p.hidden.is_none()) {
        let Ok(q) = plan(&p.rec, sampled) else { continue };
        n += 1;
        let c0 = p.rec.colors.iter().find(|c| c.index == 0).unwrap().texture;
        let t = why(c0, &p.rec.textures[&c0]);
        let s: BTreeSet<String> = q.textures.iter().filter_map(|x| why(x.0, &p.rec.textures[&x.0])).collect();
        (target, sources, none) = (target + t.is_none() as usize, sources + s.is_empty() as usize, none + q.textures.is_empty() as usize);
        if t.is_none() { *targets.entry((q.width as u64, q.height as u64)).or_default() += 1 }
        if t.is_none() && s.is_empty() {
            whole += 1;
            *sizes.entry((q.width as u64, q.height as u64)).or_default() += 1;
        }
        if let Some(t) = t { *of.entry(format!("target: {t}")).or_default() += 1 }
        for x in &s { *of.entry(format!("source: {x}")).or_default() += 1 }
        if s.len() == 1 { *alone.entry(s.into_iter().next().unwrap()).or_default() += 1 }
    }
    println!("{} passes, {n} taken and handed over: target shared {target}, every source shared {sources} ({none} sample nothing), both {whole}", used.len());
    let top = |m: BTreeMap<String, usize>| { let mut v: Vec<_> = m.into_iter().collect(); v.sort_by_key(|x| std::cmp::Reverse(x.1)); v };
    for (k, n) in top(of) { println!("{n:6} {k}") }
    println!("-- the only thing in the way of the sources:");
    for (k, n) in top(alone) { println!("{n:6} {k}") }
    let known = |x: &((u64, u64), usize)| smelt_platform::uishared::TARGET_SIZES.contains(&(x.0.0 as u32, x.0.1 as u32));
    for (what, sizes) in [("both shared", sizes), ("the target shared, whatever the sources", targets)] {
        let mut v: Vec<_> = sizes.into_iter().collect();
        v.sort_by_key(|x| std::cmp::Reverse(x.1));
        println!("-- {what}, by target size: {} of {} have words; {} sizes, those without: {:?}", v.iter().filter(|x| known(x)).map(|x| x.1).sum::<usize>(), v.iter().map(|x| x.1).sum::<usize>(), v.len(),
            v.iter().filter(|x| !known(x)).take(20).collect::<Vec<_>>());
    }
}

/// `--sources`: what stands between a pass with a shared target and a turn, if a source that is not shared is copied into shared memory ahead of
/// it, and again only once its texels changed.
fn copied(w: &World, used: &[&Pass], sampled: smelt_platform::uilive::Sampled) {
    let root = |id: u64| w.root.get(&id).copied().unwrap_or(id);
    let maker = |id: u64| w.maker.get(&root(id)).map_or("?", |m| m.as_str());
    let shared = |id: u64, t: &RecTexture| (t.usage & 4 != 0 || w.surfaces.contains(&id)) && t.mipmap_level_count == 1 && t.texture_type == 2 && t.sample_count <= 1 && t.array_length <= 1
        && [70, 80, 115].contains(&t.pixel_format) && maker(id) != "newTextureWithDescriptor:offset:";
    let kind = |id: u64| match maker(id) { m if m.contains("bytesPerRow") => "over a buffer", "newTextureWithDescriptor:offset:" => "in a heap", _ => "of its own" };
    let known = |q: &smelt_platform::uilive::Plan| smelt_platform::uishared::TARGET_SIZES.contains(&(q.width, q.height));
    let (mut taken, mut target) = (0, BTreeMap::<String, usize>::new());
    let (mut pieces, mut shapes): (BTreeMap<BTreeSet<String>, [usize; 2]>, BTreeMap<(String, bool), BTreeMap<String, usize>>) = Default::default();
    type Key = (u64, u64, u64, u64);
    let mut copies: Vec<(u64, Key, u64, u64, &str)> = vec![];
    for p in used.iter().filter(|p| p.hidden.is_none()) {
        let Ok(q) = plan(&p.rec, sampled) else { continue };
        taken += 1;
        let c0 = p.rec.colors.iter().find(|c| c.index == 0).unwrap().texture;
        let t0 = &p.rec.textures[&c0];
        if !shared(c0, t0) { *target.entry(format!("{} levels {}", kind(c0), t0.mipmap_level_count)).or_default() += 1; continue }
        let mut needs = BTreeSet::new();
        for (&(id, ..), &levels) in q.textures.iter().zip(&q.levels) {
            let t = &p.rec.textures[&id];
            if shared(id, t) { continue }
            let bytes = (0..levels).map(|l| (t.width >> l).max(1) * (t.height >> l).max(1)).sum::<u64>() * smelt_platform::uipass::texel_bytes(t.pixel_format as u32).unwrap_or(4) as u64;
            needs.insert(format!("{}{}", kind(id), if levels > 1 { ", levels read" } else { "" }));
            if known(&q) { copies.push((p.frame, (root(id), t.width << 32 | t.height, t.pixel_format, levels as u64), p.writes[&id].0, bytes, p.writes[&id].1)) }
        }
        let e = pieces.entry(needs.clone()).or_default();
        *e = [e[0] + 1, e[1] + known(&q) as usize];
        *shapes.entry((q.shape.clone(), known(&q))).or_default().entry(format!("{needs:?}")).or_default() += 1;
    }
    println!("{taken} passes taken; {} with a shared target, not shared: {target:?}", taken - target.values().sum::<usize>());
    println!("-- what else must be copied (passes, of them at a known size):");
    let mut v: Vec<_> = pieces.iter().collect();
    v.sort_by_key(|x| std::cmp::Reverse(x.1[1]));
    for (k, n) in v { println!("{:6} {:6} {k:?}", n[0], n[1]) }
    println!("-- shapes at a known size:");
    let mut v: Vec<_> = shapes.iter().filter(|x| x.0.1).collect();
    v.sort_by_key(|x| std::cmp::Reverse(x.1.values().sum::<usize>()));
    for (k, n) in v { println!("{:6} {} {n:?}", n.values().sum::<usize>(), k.0) }
    // The passes at a known size, each source kept till its texels change or the least recently used has to go.
    for most in [16u64, 32, 64, 128, 1 << 20] {
        let mut kept: HashMap<Key, (u64, u64, u64)> = HashMap::new();
        let (mut held, mut top, mut again, mut frames): (u64, u64, BTreeMap<&str, (usize, u64)>, BTreeMap<u64, u64>) = Default::default();
        for (now, &(frame, key, content, bytes, how)) in copies.iter().enumerate() {
            let now = now as u64;
            if let Some(k) = kept.get_mut(&key) && k.0 == content { k.2 = now; continue }
            let why = if let Some(k) = kept.remove(&key) { held -= k.1; how } else { "first, or let go" };
            let room = bytes.next_multiple_of(0x1000);
            while held + room > most << 20 && let Some((&old, _)) = kept.iter().min_by_key(|x| x.1.2) { held -= kept.remove(&old).unwrap().1 }
            kept.insert(key, (content, room, now));
            held += room;
            top = top.max(held);
            let a = again.entry(why).or_default();
            *a = (a.0 + 1, a.1 + bytes);
            *frames.entry(frame).or_default() += bytes;
        }
        let mut f: Vec<_> = frames.into_values().collect();
        f.sort_unstable();
        println!("-- at most {most} MiB: {} binds, {} copies {again:?}, {} KiB held at most; frames that copy {}, KiB in one: median {}, 90th {}, most {}", copies.len(), again.values().map(|x| x.0).sum::<usize>(), top >> 10,
            f.len(), f[f.len() / 2] >> 10, f[f.len() * 9 / 10] >> 10, f[f.len() - 1] >> 10);
    }
}

/// How often a pass is one of the last [`KEPT`] different ones again, in iOS's order: what keeping a built job would be worth (`--repeat`). Of the passes `plan` takes.
/// - **same**: everything `uipass::build` reads but the buffers' and textures' bytes (the recording has none), and metal2vulkan's words of the textures.
/// - **same layout**: the same blocks at the same places (pipelines, draws, what is bound, sizes in pages, where scissor and viewport change); numbers differ.
fn repeat(used: &[&Pass], sampled: smelt_platform::uilive::Sampled) {
    const KEPT: usize = 64;
    let page = |n: u64| n.next_multiple_of(0x1000);
    let mut kept: [std::collections::VecDeque<String>; 2] = Default::default();
    let mut last: HashMap<String, (u64, smelt_platform::uilive::Plan)> = HashMap::new();
    let (mut n, mut hits, mut frames) = (0, [0; 2], BTreeSet::new());
    let mut differ: BTreeMap<&str, usize> = BTreeMap::new();
    let mut draws = [0usize; 2];
    for p in used {
        let Ok(q) = plan(&p.rec, sampled) else { continue };
        n += 1;
        frames.insert(p.frame);
        let buffers: Vec<u64> = q.buffers.iter().map(|b| p.rec.buffers[b].len).collect();
        let textures: Vec<_> = q.textures.iter().zip(&q.levels).map(|((id, _, swizzle), levels)| { let t = &p.rec.textures[id]; (t.pixel_format, t.width, t.height, *levels, *swizzle) }).collect();
        // Pipelines by identity: the record's own objects live as long as it does.
        let pipelines: Vec<usize> = q.pipelines.iter().map(|x| Arc::as_ptr(x) as usize).collect();
        let head = format!("{} {} {} {} {} {pipelines:?} {textures:?} {:?}", q.width, q.height, q.format, q.load, q.undefined, q.samplers);
        let same = format!("{head} {buffers:?} {:?}", q.draws);
        let mut plain = q.draws.clone();
        let mut before = None;
        for d in &mut plain {
            // Whether the two items come again in the stream, and not what they say.
            let now = (d.scissor, d.viewport);
            let moved = before.map(|(s, v)| (s != d.scissor, v != d.viewport)).unwrap_or_default();
            before = Some(now);
            d.scissor = smelt_cmd::draws::Rect { x: moved.0 as u32, y: 0, w: 0, h: 0 };
            d.viewport = (moved.1 as u32, 0);
            d.buffers.values_mut().for_each(|b| b.offset = 0);
            if let Some((b, _)) = &mut d.index { b.offset = 0 }
            (d.count, d.first, d.base_vertex) = (0, 0, 0);
        }
        let layout = format!("{head} {:?} {plain:?}", buffers.iter().map(|b| page(*b)).collect::<Vec<_>>());
        for (i, k) in [same, layout.clone()].into_iter().enumerate() {
            if let Some(at) = kept[i].iter().position(|x| *x == k) {
                hits[i] += 1;
                draws[i] += q.draws.len();
                kept[i].remove(at);
            } else if kept[i].len() == KEPT { kept[i].pop_front(); }
            kept[i].push_back(k);
        }
        if let Some((_, o)) = last.get(&layout) {
            let mut say = |k: &'static str, x: bool| *differ.entry(k).or_default() += x as usize;
            let any = |f: &dyn Fn(&smelt_platform::uipass::Draw, &smelt_platform::uipass::Draw) -> bool| q.draws.iter().zip(&o.draws).any(|(a, b)| f(a, b));
            say("scissor", any(&|a, b| a.scissor != b.scissor));
            say("viewport", any(&|a, b| a.viewport != b.viewport));
            say("offset of a buffer", any(&|a, b| a.buffers != b.buffers));
            say("offset or start of indices", any(&|a, b| a.index != b.index || a.first != b.first || a.base_vertex != b.base_vertex));
            say("count", any(&|a, b| a.count != b.count));
        }
        last.insert(layout, (p.frame, q));
    }
    println!("REPEAT {n} passes that plan takes in {} frames; the last {KEPT} different ones kept: the same but for bytes {} ({:.1} %), the same layout {} ({:.1} %); {} different layouts in all",
        frames.len(), hits[0], 100.0 * hits[0] as f64 / n as f64, hits[1], 100.0 * hits[1] as f64 / n as f64, last.len());
    for (k, x) in differ { println!("REPEAT   from the last of its layout: {k} differs in {x}") }
}

/// How the kinds come of which a run sees few (`--rare`): how many load colour 0, of which sizes, and before how many of those a pass that loads the same size and format came at
/// most two seconds (120 frames) earlier. Only such a one makes the hook copy what the next one loads (`uilive::Ui::before`).
fn rare(used: &[&Pass], sampled: smelt_platform::uilive::Sampled) {
    let mut last: HashMap<(u64, u64, u64), u64> = HashMap::new();
    #[derive(Default)]
    struct Of { passes: usize, loads: usize, asked: usize, small: usize, frames: BTreeSet<u64>, sizes: BTreeMap<(u64, u64), usize> }
    let mut kinds: BTreeMap<&str, Of> = BTreeMap::new();
    for p in used.iter().filter(|p| p.hidden.is_none()) {
        let Some(c) = p.rec.colors.iter().find(|c| c.index == 0) else { continue };
        let t = &p.rec.textures[&c.texture];
        let key = (t.width, t.height, t.pixel_format);
        let before = last.get(&key).is_some_and(|f| p.frame.abs_diff(*f) <= 120);
        if c.load == 1 && p.rec.level == 0 { last.insert(key, p.frame); }
        let Ok(x) = plan(&p.rec, sampled) else { continue };
        let all = [("depth", x.depth.is_some()), ("ASTC", x.astc), ("nothing drawn", x.draws.is_empty()), ("554", x.ten), ("part", x.part.is_some()), ("RGBA16F", x.format == 115), ("every pass", true)];
        for (k, _) in all.iter().filter(|k| k.1) {
            let o = kinds.entry(k).or_default();
            o.passes += 1;
            o.loads += x.load as usize;
            o.asked += (x.load && before) as usize;
            o.small += (x.load && t.width * t.height <= 512 * 512) as usize;
            o.frames.insert(p.frame);
            *o.sizes.entry((t.width, t.height)).or_default() += 1;
        }
    }
    for (k, o) in kinds {
        let mut s: Vec<_> = o.sizes.iter().map(|(s, n)| (*n, format!("{}x{} {n}", s.0, s.1))).collect();
        s.sort_by(|a, b| b.0.cmp(&a.0));
        println!("RARE {k}: {} passes that plan takes in {} frames ({:?} to {:?}); {} load, {} of them behind one of the same size, {} of at most 512x512 pixels; {} sizes: {}", o.passes, o.frames.len(),
            o.frames.first(), o.frames.last(), o.loads, o.asked, o.small, s.len(), s.iter().take(14).map(|x| x.1.as_str()).collect::<Vec<_>>().join(", "));
    }
}

/// What of a frame can overlap, by the recorded order, and what a frame would take (`--frames`). A pass waits for an earlier one that draws what it samples or loads,
/// or that samples or draws what it draws. Colour 0 alone: the others are never stored. A view counts as its texture, and any level as all of it.
/// The times are a model with the phone's numbers (sess12, sess13), in microseconds: the CPU makes one pass after the other; the GPU takes `busy` for a pass and
/// is done `latency` after the kick when nothing is before it. `texels`: a pass whose copied textures are over 4 MB costs that much more to make.
fn frames(w: &World, used: &[&Pass], sampled: smelt_platform::uilive::Sampled) {
    struct Job { reads: Vec<u64>, writes: u64, full: bool, big: bool, taken: bool }
    let mut all: BTreeMap<u64, Vec<Job>> = BTreeMap::new();
    for p in used {
        let Some(c0) = p.rec.colors.iter().find(|c| c.index == 0) else { continue };
        let mut reads: Vec<u64> = p.rec.cmds.iter().filter_map(|c| match c { RecCmd::FragmentTexture { texture, .. } => *texture, _ => None }).collect();
        reads.sort();
        reads.dedup();
        let big: u64 = reads.iter().filter_map(|t| p.rec.textures.get(t)).map(|t| t.width * t.height * 4).sum();
        if c0.load == 1 { reads.push(c0.texture) }
        let of = |t: &u64| *w.views.get(t).unwrap_or(t);
        reads.iter_mut().for_each(|t| *t = of(t));
        let full = p.rec.textures.get(&c0.texture).is_some_and(|t| t.width * t.height > 1_000_000);
        all.entry(p.frame).or_default().push(Job { reads, writes: of(&c0.texture), full, big: big > 4_000_000, taken: plan(&p.rec, sampled).is_ok() });
    }
    let median = |v: &mut Vec<f64>| { v.sort_by(f64::total_cmp); v.get(v.len() / 2).copied().unwrap_or(0.0) };
    let deps = |f: &[Job]| -> Vec<Vec<usize>> {
        (0..f.len()).map(|i| (0..i).filter(|&j| f[i].reads.contains(&f[j].writes) || f[j].writes == f[i].writes || f[j].reads.contains(&f[i].writes)).collect()).collect()
    };
    // The frame's end: `fences`: the GPU waits for a dependency, and the CPU for a free slot alone; else the CPU waits before the kick. `row`: every pass waits for the one
    // before it. `cores`: threads that make jobs; the kicks stay in order, on one. The numbers (us) are the phone's with iOS on: making and the kick call from fen2's rows,
    // three at once, the GPU waiting (12 rounds of passes that read little, 8 of others): the medians, with `slow` the upper quarter. The latency of a job alone: sess14's, `slow`:
    // sess15's one at a time. How long the GPU is busy behind another job: a full-screen pass from fence2 (iOS off: 456 to 749); with smaller ones a guess near Vulkan's, 0.42 to
    // 0.47 ms a pass over frames of 8 or 9 (gpu-host's own count, fps-safe, fps-half, all5).
    let time = |f: &[Job], slots: usize, fences: bool, texels: bool, cores: usize, row: bool, slow: bool| -> f64 {
        let d = if row { (0..f.len()).map(|i| i.checked_sub(1).into_iter().collect()).collect() } else { deps(f) };
        let (mut cpu, mut gpu) = (0.0f64, 0.0f64);
        let mut makers = vec![0.0f64; cores];
        let mut end = vec![0.0f64; f.len()];
        for (i, j) in f.iter().enumerate() {
            let copies = texels && j.big;
            let (make, kick) = match (copies, slow) { (false, false) => (445.0, 250.0), (false, true) => (580.0, 345.0), (true, false) => (1860.0, 385.0), (true, true) => (2155.0, 515.0) };
            let (busy, latency) = if j.full { (590.0, if slow { 1400.0 } else { 1100.0 }) } else { (390.0, if slow { 1200.0 } else { 850.0 }) };
            let m = (0..cores).min_by(|&a, &b| makers[a].total_cmp(&makers[b])).unwrap_or(0);
            let mut from = makers[m];
            if i >= slots { let mut e: Vec<f64> = end[..i].to_vec(); e.sort_by(f64::total_cmp); from = from.max(e[i - slots]) }
            makers[m] = from + make;
            cpu = cpu.max(makers[m]);
            if !fences { cpu = d[i].iter().map(|&k| end[k]).fold(cpu, f64::max) }
            cpu += kick;
            // One thread does it all.
            if cores == 1 { makers[m] = cpu }
            let ready = d[i].iter().map(|&k| end[k]).fold(cpu, f64::max);
            // Behind others the GPU goes on at once; alone, or after a wait for a dependency, it takes the latency.
            let start = ready.max(gpu);
            end[i] = if gpu > ready { start + busy } else { ready + if fences && !d[i].is_empty() && ready > cpu { busy } else { latency } };
            gpu = end[i];
        }
        end.iter().copied().fold(0.0, f64::max)
    };
    // The model held to what was measured: rows of 16 passes that read little, 3 slots.
    let same: Vec<Job> = (0..16).map(|_| Job { reads: vec![], writes: 0, full: true, big: false, taken: true }).collect();
    let pace = |fences, slow| 16e6 / time(&same, 3, fences, false, 1, true, slow);
    println!("FRAMES check: a row of 16 full-screen passes: GPU waits {:.0} to {:.0} a second (fen2, six shapes of all sizes: 484 to 2659, median 974), CPU waits {:.0} to {:.0} (237 to 1600, 527)", pace(true, true), pace(true, false), pace(false, true), pace(false, false));
    println!("FRAMES {} with a pass; passes a frame -> frames, deps: passes that wait for another, chain: longest, then the model's ms a frame", all.len());
    for (lo, hi) in [(1, 5), (6, 9), (10, 12), (13, 20), (21, 27), (28, 33), (34, 60), (61, 1000)] {
        let v: Vec<&Vec<Job>> = all.values().filter(|f| (lo..=hi).contains(&f.len())).collect();
        if v.is_empty() { continue }
        let mut col = |f: &dyn Fn(&[Job]) -> f64| median(&mut v.iter().map(|x| f(x)).collect());
        let chain = |f: &[Job]| { let d = deps(f); let mut c = vec![1usize; f.len()]; for i in 0..f.len() { c[i] = 1 + d[i].iter().map(|&k| c[k]).max().unwrap_or(0) } c.into_iter().max().unwrap_or(0) as f64 };
        println!("FRAMES {lo:3}-{hi:<4} {:5} frames; taken {:.0}%, full-screen {}, over 4 MB {}; deps {}, chain {}",
            v.len(), 100.0 * v.iter().flat_map(|f| f.iter()).filter(|j| j.taken).count() as f64 / v.iter().map(|f| f.len()).sum::<usize>() as f64,
            col(&|f| f.iter().filter(|j| j.full).count() as f64), col(&|f| f.iter().filter(|j| j.big).count() as f64),
            col(&|f| deps(f).iter().filter(|d| !d.is_empty()).count() as f64), col(&chain));
        for (name, slots, fences, texels, cores, row) in [("one at a time", 1, false, true, 1, true), ("3 slots, CPU waits", 3, false, true, 1, false), ("3 slots, GPU waits", 3, true, true, 1, false), ("one chain, CPU waits", 3, false, true, 1, true),
            ("one chain, GPU waits", 3, true, true, 1, true), ("one chain, CPU waits, no texel copies", 3, false, false, 1, true), ("one chain, GPU waits, no texel copies", 3, true, false, 1, true), ("the same, 6 slots, 2 cores", 6, true, false, 2, true)] {
            println!("FRAMES     {name}: {:.1} to {:.1} ms", col(&|f| time(f, slots, fences, texels, cores, row, false)) / 1e3, col(&|f| time(f, slots, fences, texels, cores, row, true)) / 1e3);
        }
    }
}

/// The rows from event to event, asked of `uirow::row` (`--whole`). A run: passes next to each other that it takes together, two at least; a row falls into runs from its beginning on.
fn whole(w: &World, all: &[Pass], sampled: smelt_platform::uilive::Sampled) {
    use smelt_platform::uirow::{Asked, Begin, Read, Row, Takes, row};
    use smelt_platform::uilive::Plan;
    struct One<'a> { p: &'a Pass, plan: Result<Plan, String>, picture: (u64, u64), shared: bool }
    let at = |t: u64| (*w.views.get(&t).unwrap_or(&t), w.first.get(&t).copied().unwrap_or(0));
    let mut lifted: BTreeMap<String, usize> = BTreeMap::new();
    let passes: Vec<One> = all.iter().map(|p| {
        let c0 = p.rec.colors.iter().find(|c| c.index == 0).map_or(0, |c| c.texture);
        let (image, first) = at(c0);
        let plan = plan(&p.rec, sampled).map_err(|e| reason(&e)).and_then(|q| if p.rec.pipelines.values().any(|x| x.vertex.name == "displayPresentVertex") { Err("the host's own".into()) } else { Ok(q) });
        if let Err(e) = &plan { *lifted.entry(e.clone()).or_default() += 1 }
        One { p, plan, picture: (image, first + p.rec.level as u64), shared: w.maker.get(&image).is_none_or(|m| m != "newTextureWithDescriptor:offset:") }
    }).collect();
    println!("WHOLE refused by the planner: {lifted:?}");
    // By command buffer, a cut one with what it goes on in.
    let by: HashMap<u64, &Vec<String>> = w.order.iter().map(|(b, o)| (*b, o)).collect();
    let later: HashSet<u64> = w.goes_on.values().copied().collect();
    let place: HashMap<usize, usize> = passes.iter().enumerate().map(|(i, p)| (p.p.began, i)).collect();
    let mut rows: Vec<Vec<usize>> = vec![];
    let starts = w.order.iter().map(|x| x.0).chain(w.goes_on.keys().copied().filter(|b| !by.contains_key(b))).filter(|b| !later.contains(b)).collect::<BTreeSet<_>>();
    for b in starts {
        let (mut b, mut r) = (Some(b), vec![]);
        while let Some(x) = b {
            for what in by.get(&x).into_iter().flat_map(|o| o.iter()) {
                match what.strip_prefix('p').and_then(|n| n.parse().ok()).and_then(|n: usize| place.get(&n)) {
                    Some(&i) => r.push(i),
                    None => rows.push(std::mem::take(&mut r)),
                }
            }
            b = w.goes_on.get(&x).copied();
        }
        rows.push(r);
    }
    rows.retain(|r| r.len() > 1);
    let settings = |r: &Vec<usize>| r.iter().any(|&i| passes[i].p.frame >= 1245 && passes[i].p.rec.colors.first().and_then(|c| passes[i].p.rec.textures.get(&c.texture)).is_some_and(|t| (t.width, t.height, t.mipmap_level_count) == (512, 224, 6)));
    println!("WHOLE {} rows of two passes and more, {} passes; {} of Settings", rows.len(), rows.iter().map(Vec::len).sum::<usize>(), rows.iter().filter(|r| settings(r)).count());
    let plan_of = |run: &[usize], takes: Takes| -> Result<Row, No> {
        let ones: Vec<&One> = run.iter().map(|&i| &passes[i]).collect();
        let mut asked = vec![];
        for (k, o) in ones.iter().enumerate() {
            let Ok(q) = &o.plan else { return Err(No("planner".into(), String::new())) };
            let last = |x: (u64, u64)| ones[..k].iter().rposition(|y| y.picture == x);
            let drawn = q.textures.iter().enumerate().filter_map(|(i, t)| {
                let (image, first) = at(t.0);
                let l: Vec<_> = (0..o.p.rec.textures.get(&t.0)?.mipmap_level_count.max(1)).map(|l| last((image, first + l))).collect();
                l.iter().any(Option::is_some).then_some((i, l))
            }).collect();
            asked.push(Asked { rec: &o.p.rec, plan: q, shared: o.shared, before: last(o.picture), drawn, covered: true });
        }
        row(&asked, takes)
    };
    let off = Takes { loads: false, screen: false, formats: false, levels: false };
    for (name, takes) in [("2 any pictures", off), ("3 loads", Takes { loads: true, ..off }), ("4 the screen", Takes { loads: true, screen: true, ..off }), ("5 both formats", Takes { levels: false, ..Takes::ALL }), ("6 several levels", Takes::ALL)] {
        let (mut n, mut of, mut whole, mut turns, mut wholes) = (0, 0, 0, 0, 0);
        let mut why: BTreeMap<String, usize> = BTreeMap::new();
        let (mut waits, mut hers, mut begins, mut reads, mut groups, mut most) = (0, 0, [0usize; 3], [0usize; 2], vec![], 0);
        for r in &rows {
            let (mut i, mut got) = (0, vec![]);
            while i + 1 < r.len() {
                // The longest run from here on: a pass that cannot be added ends it, for the plan of its beginning does not change by what comes after.
                let mut best = None;
                for j in i + 2..=r.len() {
                    match plan_of(&r[i..j], takes) {
                        Ok(x) => best = Some((j, x)),
                        Err(no) => { *why.entry(no.0).or_default() += 1; break }
                    }
                }
                match best { Some((j, x)) => { got.push((i, x)); i = j } None => i += 1 }
            }
            for (i, x) in &got {
                n += 1;
                of += x.steps.len();
                most = most.max(x.steps.len());
                groups.push(x.steps.last().unwrap().group + 1);
                for (k, s) in x.steps.iter().enumerate() {
                    begins[match s.begin { Begin::Clear => 0, Begin::On => 1, Begin::Ahead => 2 }] += 1;
                    for y in s.reads.values() { reads[matches!(y, Read::Levels(_)) as usize] += 1 }
                    // `uilive/picture.rs`: it drew what this one reads, or the same picture, or read where this one draws; a texture counts as all its levels.
                    let (me, reads_of) = (&passes[r[i + k]], |o: &One| o.plan.as_ref().unwrap().textures.iter().map(|t| at(t.0).0).collect::<Vec<_>>());
                    let order: BTreeSet<usize> = (0..k).filter(|&j| { let o = &passes[r[i + j]]; reads_of(me).contains(&o.picture.0) || o.picture == me.picture || reads_of(o).contains(&me.picture.0) }).collect();
                    assert!(s.after.iter().all(|j| order.contains(j)), "pass {k} of a run waits for {:?}, by the other rule for {order:?} alone", s.after);
                    (waits, hers) = (waits + s.after.len(), hers + order.len());
                }
            }
            let all_of = got.len() == 1 && got[0].1.steps.len() == r.len();
            whole += all_of as usize;
            if settings(r) { (turns, wholes) = (turns + got.len(), wholes + all_of as usize) }
        }
        groups.sort();
        println!("WHOLE {name}: {n} runs, {of} passes, longest {most}, {whole} rows whole; Settings {turns} turns, {wholes} whole; clears {}, goes on {}, copied ahead {}; reads one level {}, several {}; groups {:?} at the median, {:?} at most; waits {waits}, by the other rule {hers}; what ended a run {why:?}",
            begins[0], begins[1], begins[2], reads[0], reads[1], groups.get(groups.len() / 2), groups.last());
    }
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let since: u64 = a.iter().position(|x| x == "--since-frame").map_or(1245, |i| a[i + 1].parse().unwrap());
    let dev = Device::from_queries(DeviceDescription::from_khronos_json(&std::fs::read_to_string(&a[1]).unwrap(), None).unwrap()).unwrap();
    let (w, all) = passes(Path::new(&a[0]), &dev);
    println!("{} passes in all; {} pipelines, {} without a push block:", all.len(), w.pipelines.len(), w.without.values().sum::<usize>());
    for (k, n) in &w.without { println!("  {n} {k}") }

    if a.iter().any(|x| x == "--push") {
        let mut v: Vec<String> = w.pipelines.values().filter_map(|p| Some((p, p.push.as_ref()?))).map(|(p, f)| format!("{}+{} {f:?}", p.vertex.name, p.fragment.as_ref().map_or("", |x| x.name.as_str()))).collect();
        v.sort();
        v.dedup();
        for x in v { println!("PUSH {x}") }
        return;
    }

    let sampled: smelt_platform::uilive::Sampled = |_: &RecTexture| Some((0, [2, 3, 4, 5]));
    // The host's own present pass is no pass of iOS's.
    let own = |p: &Pass| p.rec.pipelines.values().any(|x| x.vertex.name == "displayPresentVertex");
    let used: Vec<&Pass> = all.iter().filter(|p| p.frame >= since && !own(p)).collect();
    if a.iter().any(|x| x == "--rare") {
        return rare(&used, sampled);
    }
    if a.iter().any(|x| x == "--frames") {
        return frames(&w, &used, sampled);
    }
    if a.iter().any(|x| x == "--whole") {
        return whole(&w, &all, sampled);
    }
    if a.iter().any(|x| x == "--repeat") {
        return repeat(&used, sampled);
    }
    if a.iter().any(|x| x == "--shared") {
        return shared(&w, &all, &used, sampled);
    }
    if a.iter().any(|x| x == "--sources") {
        return copied(&w, &used, sampled);
    }
    let by_rows = a.iter().any(|x| x == "--rows");
    // Of every pass of the recording: the row's reader says itself which it wants. The host's own is named.
    let used = if by_rows { all.iter().collect() } else { used };
    struct Row { sort: usize, draws: u64, first: Option<String>, all: BTreeSet<String>, detail: Vec<(String, String)> }
    let rows: Vec<Row> = used.iter().map(|p| {
        let c0 = p.rec.colors.iter().find(|c| c.index == 0);
        let load = c0.map_or(3, |c| c.load);
        let mut row = Row { sort: [2, 1, 0, 3][load.min(3) as usize], draws: smelt_platform::bridge::draws(&p.rec), first: None, all: BTreeSet::new(), detail: vec![] };
        let mut r = p.rec.clone();
        let mut step = 0;
        // `uipass::build`'s limits, on the draws as they are.
        let t: u64 = p.rec.cmds.iter().map(|c| {
            let (primitive, count, instances) = match *c {
                RecCmd::Draw { primitive, count, .. } | RecCmd::DrawIndexed { primitive, count, .. } => (primitive, count, 1),
                RecCmd::DrawInstanced { primitive, count, instances, .. } | RecCmd::DrawIndexedInstanced { primitive, count, instances, .. } => (primitive, count, instances),
                _ => return 0,
            };
            instances * match primitive { 4 => count.saturating_sub(2), 3 => count / 3, _ => 0 }
        }).sum();
        if t > smelt_platform::pvrexec::MAX_TRIANGLES_PER_PASS { row.all.insert("ui-limit: triangles".into()); row.detail.push(("ui-limit: triangles".into(), format!("{t}"))); }
        if row.draws as usize > smelt_platform::pvrexec::MAX_IOS_DRAWS_PER_PASS { row.all.insert("ui-limit: draws".into()); }
        loop {
            match plan(&r, sampled) {
                Ok(_) => break,
                Err(no) => {
                    let mut k = reason(&no);
                    // First only the samplers that stay at level 0.
                    if k == "ui-mipmaps" {
                        let plain: Vec<u64> = r.pipelines.keys().copied().filter(|id| !w.levels.contains(id)).collect();
                        let mut any = false;
                        for id in plain {
                            if let Some(x) = &mut Arc::make_mut(r.pipelines.get_mut(&id).unwrap()).push {
                                let n = x.fields.len();
                                x.fields.retain(|f| f.value != PushValue::ConstexprSampler);
                                any |= n != x.fields.len();
                            }
                        }
                        k = "ui-mipmaps: a sampler that reads levels".into();
                        if any && plan(&r, sampled).map_err(|e| reason(&e)).err().as_deref() != Some("ui-mipmaps") {
                            k = "ui-mipmaps: samplers of level 0 alone".into();
                            row.detail.push((k.clone(), String::new()));
                            row.all.insert(k);
                            continue;
                        }
                    }
                    row.detail.push((k.clone(), no.1.clone()));
                    row.all.insert(k);
                    step += 1;
                    if step > 40 || !lift(&mut r, &no) { row.all.insert("(nothing after it was looked at)".into()); break }
                }
            }
        }
        if let Some(what) = p.hidden { row.all.insert(format!("hook: not offered, colour 0 is {what}")); }
        if p.depth { row.all.insert("(has a depth attachment)".into()); }
        row.first = row.detail.first().map(|x| x.0.clone());
        if by_rows {
            let t0 = c0.and_then(|c| p.rec.textures.get(&c.texture).map(|t| (c.texture & 0xffff_ffff, t)));
            println!("PASS\t{}\t{}\t{}\t{t}\t{}\t{load}\t{}\t{}", p.began, p.frame, row.draws, t0.map_or("-".into(), |(id, t)| format!("{id} {}x{} f{} L{} l{} s{}", t.width, t.height, t.pixel_format, t.mipmap_level_count, p.rec.level, t.sample_count)),
                if own(p) { "host" } else { "ios" }, row.all.iter().cloned().collect::<Vec<_>>().join("|"));
        }
        row
    }).collect();
    if by_rows {
        for (b, o) in &w.order { println!("BUFFER\t{b}\t{}", o.join(" ")) }
        return;
    }
    {
        // The large passes: what they ask of the parameter memory at 16 output words a corner (no compile is at hand), and which nothing else stops.
        println!("== over 1000 triangles: step, passes, refused by nothing else, too much for uipass's bounds; most bytes of corners, most tiles");
        let mut size: BTreeMap<&str, (u64, u64, u64)> = BTreeMap::new();
        for (p, row) in used.iter().zip(&rows) {
            let Ok(plan) = plan(&p.rec, sampled) else { continue };
            if !row.all.is_empty() { continue }
            let e = size.entry(if uipass::over(&plan.draws, uipass::scissors_most(uipass::target_for(plan.width, plan.height), plan.format)).is_some() { "ui-scissors" } else { "drawn" }).or_default();
            *e = (e.0 + 1, e.1 + row.draws, e.2.max(uipass::scissors(&plan.draws)));
        }
        println!("== taken so far, but with more changes of the scissor than one that drew: passes, draws, most changes");
        for (k, e) in &size { println!("SIZE {k}: {e:?}") }
        // Of each full-screen shape: passes, those with more than 17 changes (what the table held before 2026-12-23: the GPU dropped the others), the most.
        let mut full: BTreeMap<String, (u64, u64, u64)> = BTreeMap::new();
        for p in &used {
            let Ok(q) = plan(&p.rec, sampled) else { continue };
            if (q.width, q.height) != (780, 1740) { continue }
            let n = uipass::scissors(&q.draws);
            let e = full.entry(q.shape.clone()).or_default();
            *e = (e.0 + 1, e.1 + (n > 17) as u64, e.2.max(n));
        }
        for (k, e) in &full { println!("SCISSORS {e:?} {k}") }
        let mut steps: BTreeMap<(u64, u64), [u64; 5]> = BTreeMap::new();
        for (p, row) in used.iter().zip(&rows) {
            let Ok(plan) = plan(&p.rec, sampled) else { continue };
            let n = uipass::triangles(&plan.draws);
            let tiles = plan.draws.iter().map(|d| d.instances as u64 * uipass::tiles_of(d.scissor)).sum::<u64>();
            let step = [(0, 1000), (1000, 2000), (2000, 2500), (2500, 3000), (3000, 3300), (3300, u64::MAX)].into_iter().find(|s| n > s.0 && n <= s.1).unwrap_or_default();
            let e = steps.entry(step).or_default();
            let corners = n * 3 * 64;
            e[0] += 1;
            e[1] += row.all.iter().all(|x| x == "ui-limit: triangles") as u64;
            e[2] += (corners > uipass::CORNERS_MOST || uipass::over(&plan.draws, uipass::scissors_most(uipass::target_for(plan.width, plan.height), plan.format)).is_some()) as u64;
            e[3] = e[3].max(corners);
            e[4] = e[4].max(tiles);
        }
        for (s, e) in &steps { println!("STEP {}-{}: {e:?}", s.0, s.1) }
    }
    {
        // The passes whose colour 0 is RGBA16F: what lies behind it, how it begins and ends, and with what it is drawn.
        let mut n: BTreeMap<String, (usize, BTreeSet<(u64, u64)>)> = BTreeMap::new();
        for p in &used {
            let of = |c: &RecAttachment| p.rec.textures.get(&c.texture).map_or(0, |t| t.pixel_format);
            let mut c = p.rec.colors.clone();
            c.sort_by_key(|c| c.index);
            let Some(c0) = c.first().filter(|c| c.index == 0 && of(c) == 115) else { continue };
            let names = p.rec.pipelines.values().map(|x| format!("{}+{}", x.vertex.name, x.fragment.as_ref().map_or("-", |f| f.name.as_str()))).collect::<BTreeSet<_>>().into_iter().collect::<Vec<_>>().join(",");
            let t = &p.rec.textures[&c0.texture];
            let k = format!("{:?} depth {} {}", c.iter().map(|c| (c.index, of(c), c.load, c.store, c.clear.map(f64::from_bits))).collect::<Vec<_>>(), p.depth, names);
            let e = n.entry(k).or_default();
            e.0 += 1;
            e.1.insert((t.width, t.height));
        }
        println!("== depth and stencil");
        for (k, n) in w.notes.borrow().iter() { println!("{n:6} {k}") }
        println!("== lines");
        let mut lines: BTreeMap<String, usize> = BTreeMap::new();
        for p in &used {
            let mut pipe = String::new();
            for c in &p.rec.cmds {
                let (kind, primitive, count, instances) = match *c {
                    RecCmd::Pipeline(id) => { pipe = id.map_or("nil".into(), |i| { let x = &p.rec.pipelines[&i]; format!("{}+{} ({})", x.vertex.name, x.fragment.as_ref().map_or("-", |f| f.name.as_str()), w.points.get(&i).map_or("", |s| s.as_str())) }); continue }
                    RecCmd::Draw { primitive, count, .. } => ("draw", primitive, count, 1),
                    RecCmd::DrawIndexed { primitive, count, .. } => ("indexed", primitive, count, 1),
                    RecCmd::DrawInstanced { primitive, count, instances, .. } => ("draw", primitive, count, instances),
                    RecCmd::DrawIndexedInstanced { primitive, count, instances, .. } => ("indexed", primitive, count, instances),
                    _ => continue,
                };
                if primitive != 3 && primitive != 4 {
                    *lines.entry(format!("primitive {primitive} {kind} {count} corners, {instances} instances: {pipe}, colour 0 {}", p.rec.colors.first().and_then(|c| p.rec.textures.get(&c.texture)).map_or(0, |t| t.pixel_format))).or_default() += 1;
                }
            }
        }
        for (k, n) in &lines { println!("{n:6} {k}") }
        println!("== passes with lines or points: runs of draws (T triangles, S strips, L lines, P points: how many draws, and their corners), pipelines, colours, depth");
        let (mut orders, mut whole): (BTreeMap<String, usize>, BTreeMap<String, usize>) = Default::default();
        for p in &used {
            let mut runs: Vec<(char, u64, u64)> = Vec::new();
            for c in &p.rec.cmds {
                let (primitive, corners) = match *c {
                    RecCmd::Draw { primitive, count, .. } | RecCmd::DrawIndexed { primitive, count, .. } => (primitive, count),
                    RecCmd::DrawInstanced { primitive, count, instances, .. } | RecCmd::DrawIndexedInstanced { primitive, count, instances, .. } => (primitive, count * instances),
                    _ => continue,
                };
                let kind = "PLKTS".chars().nth(primitive as usize).unwrap_or('?');
                match runs.last_mut() { Some(r) if r.0 == kind => (r.1, r.2) = (r.1 + 1, r.2 + corners), _ => runs.push((kind, 1, corners)) }
            }
            if !runs.iter().any(|r| "PLK".contains(r.0)) { continue }
            let t = |i: u64| p.rec.textures.get(&i).map_or("?".into(), |t| format!("{} {}x{}", t.pixel_format, t.width, t.height));
            let depth = p.rec.pipelines.values().any(|q| q.depth_pixel_format != 0);
            let rest = format!("{} pipelines, colours {:?}, load {:?}, depth {depth}", p.rec.pipelines.len(), p.rec.colors.iter().map(|c| t(c.texture)).collect::<Vec<_>>(), p.rec.colors.iter().map(|c| c.load).collect::<Vec<_>>());
            *orders.entry(format!("{}, {rest}", runs.iter().map(|r| r.0).collect::<String>())).or_default() += 1;
            *whole.entry(runs.iter().map(|r| format!("{}{}:{}", r.0, r.1, r.2)).collect::<Vec<_>>().join(" ")).or_default() += 1;
        }
        for (k, n) in orders.iter().chain(&whole) { println!("{n:6} {k}") }
        #[cfg(feature = "turn")]
        {
            println!("== passes into a part of their target: passes, draws; colour 0's format and load action; what else refuses them");
            let mut n: BTreeMap<String, (usize, usize, BTreeSet<String>)> = BTreeMap::new();
            for (p, r) in used.iter().zip(&rows).filter(|(p, _)| p.rec.part.is_some()) {
                let c = p.rec.colors.iter().find(|c| c.index == 0).unwrap();
                let t = &p.rec.textures[&c.texture];
                let e = n.entry(format!("format {} load {}, {:?}", t.pixel_format, c.load, r.all)).or_default();
                let (w, h) = p.rec.part.unwrap();
                e.0 += 1;
                e.1 += p.rec.cmds.iter().filter(|c| matches!(c, RecCmd::Draw { .. } | RecCmd::DrawIndexed { .. } | RecCmd::DrawInstanced { .. } | RecCmd::DrawIndexedInstanced { .. })).count();
                e.2.insert(format!("{w}x{h} of {}x{}", t.width, t.height));
            }
            for (k, (p, d, s)) in &n { println!("{p:6} {d:6} {k}; {} sizes, {}", s.len(), s.iter().take(4).cloned().collect::<Vec<_>>().join(", ")) }
        }
        println!("== passes into RGBA16F: (index, format, load action, store action, clear colour)");
        for (k, (n, s)) in n { println!("{n:6} {k} | {} sizes, {:?} to {:?}", s.len(), s.iter().min_by_key(|s| s.0 * s.1).unwrap(), s.iter().max_by_key(|s| s.0 * s.1).unwrap()) }
    }
    // Two kinds of target as the planner sees them: RGBA16F, and any beside a depth buffer.
    for (what, is) in [("into RGBA16F", &(|p: &Pass, t: &RecTexture| !p.depth && t.pixel_format == 115) as &dyn Fn(&Pass, &RecTexture) -> bool), ("with a depth buffer", &|p, _| p.depth)] {
        let mut n: BTreeMap<String, (usize, u64, BTreeSet<(u64, u64)>)> = BTreeMap::new();
        for (p, r) in used.iter().zip(&rows) {
            let Some(c) = p.rec.colors.iter().find(|c| c.index == 0) else { continue };
            let t = &p.rec.textures[&c.texture];
            if !is(p, t) { continue }
            let not = r.all.iter().filter(|x| !x.starts_with('(')).cloned().collect::<Vec<_>>().join(" + ");
            let key = format!("format {} load {} level {}{}: {}", t.pixel_format, c.load, p.rec.level.min(1), if p.rec.part.is_some() { " part" } else { "" }, if not.is_empty() { "TAKEN" } else { &not });
            let e = n.entry(key).or_default();
            (e.0, e.1) = (e.0 + 1, e.1 + r.draws);
            e.2.insert(((t.width >> p.rec.level).max(1), (t.height >> p.rec.level).max(1)));
        }
        println!("== passes {what} as the planner has them: passes, draws, sizes");
        for (k, (p, d, s)) in &n { println!("{p:6} {d:6} {:4} {k}", s.len()) }
    }
    #[cfg(feature = "levels")]
    {
        // The passes taken that draw into a level: how large the level is, and with what.
        let mut n: BTreeMap<(u64, u64, String), usize> = BTreeMap::new();
        for (p, r) in used.iter().zip(&rows).filter(|(p, r)| p.rec.level > 0 && r.all.iter().all(|x| x.starts_with('('))) {
            let c0 = &p.rec.textures[&p.rec.colors.iter().find(|c| c.index == 0).unwrap().texture];
            let names = p.rec.pipelines.values().map(|x| format!("{}+{}", x.vertex.name, x.fragment.as_ref().map_or("-", |f| f.name.as_str()))).collect::<BTreeSet<_>>().into_iter().collect::<Vec<_>>().join(",");
            *n.entry(((c0.width >> p.rec.level).max(1), (c0.height >> p.rec.level).max(1), names)).or_default() += 1;
            let _ = r;
        }
        println!("== taken passes that draw into a level");
        for ((w, h, names), n) in n { println!("{n:6} {w}x{h} {names}") }
    }
    let real = |r: &Row| r.all.iter().filter(|x| !x.starts_with('(')).cloned().collect::<BTreeSet<_>>();
    for (sort, name) in ["CLEAR", "LOAD", "DONTCARE", "no colour 0", "ALL"].iter().enumerate() {
        let of: Vec<&Row> = rows.iter().filter(|r| sort == 4 || r.sort == sort).collect();
        if of.is_empty() { continue }
        let (n, d) = (of.len(), of.iter().map(|r| r.draws).sum::<u64>());
        let share = |x: &[&Row]| { let y: u64 = x.iter().map(|r| r.draws).sum(); format!("{:6} passes {:5.1} %  {:7} draws {:5.1} %", x.len(), 100.0 * x.len() as f64 / n as f64, y, 100.0 * y as f64 / d.max(1) as f64) };
        println!("\n== {name}: {n} passes, {d} draws");
        println!("{} | taken", share(&of.iter().copied().filter(|r| real(r).is_empty()).collect::<Vec<_>>()));
        let keys: BTreeSet<String> = of.iter().flat_map(|r| r.all.iter().cloned()).collect();
        let mut lines: Vec<(usize, String)> = keys.iter().map(|k| {
            let has: Vec<&Row> = of.iter().copied().filter(|r| r.all.contains(k)).collect();
            let first = has.iter().filter(|r| r.first.as_ref() == Some(k)).count();
            let alone: Vec<&Row> = has.iter().copied().filter(|r| real(r).len() == 1).collect();
            (has.len(), format!("{} | {k} | first {first} | alone {}, {} draws", share(&has), alone.len(), alone.iter().map(|r| r.draws).sum::<u64>()))
        }).collect();
        lines.sort_by_key(|x| std::cmp::Reverse(x.0));
        for l in &lines { println!("{}", l.1) }
        // The best next set to lift, again and again.
        println!("-- lifted one set after the other:");
        let mut open: BTreeSet<String> = BTreeSet::new();
        for _ in 0..14 {
            let mut sets: BTreeMap<BTreeSet<String>, (usize, u64)> = BTreeMap::new();
            for r in &of {
                let left: BTreeSet<String> = real(r).difference(&open).cloned().collect();
                if !left.is_empty() { let e = sets.entry(left).or_default(); e.0 += 1; e.1 += r.draws; }
            }
            // What a set opens counts the passes of its subsets too.
            let Some((best, _)) = sets.keys().map(|s| (s.clone(), sets.iter().filter(|(k, _)| k.is_subset(s)).map(|x| x.1.0).sum::<usize>() as f64 / s.len() as f64)).max_by(|a, b| a.1.total_cmp(&b.1)) else { break };
            open.extend(best.iter().cloned());
            println!("{} | + {}", share(&of.iter().copied().filter(|r| real(r).is_subset(&open)).collect::<Vec<_>>()), best.into_iter().collect::<Vec<_>>().join(" + "));
        }
    }
    // Which details each reason was given with.
    println!("\n== details");
    let mut det: BTreeMap<(String, String), usize> = BTreeMap::new();
    for (k, d) in rows.iter().flat_map(|r| &r.detail) { *det.entry((k.clone(), d.clone())).or_default() += 1 }
    let mut det: Vec<_> = det.into_iter().collect();
    det.sort_by_key(|x| (x.0.0.clone(), std::cmp::Reverse(x.1)));
    let mut last = (String::new(), 0);
    for ((k, d), n) in det {
        if last.0 != k { last = (k.clone(), 0) }
        last.1 += 1;
        if last.1 <= 12 { println!("{n:6} {k} [{}]", d.chars().take(150).collect::<String>()) }
    }
}
