#!/usr/bin/env python3
"""Dry census of the recorded iOS pipelines through smelt-shaderc (IOS-SHADER-NEEDS.md, section "Census").

usage: census.py RUN_DIR [--since-frame 1245] [--work DIR] [--raw]
RUN_DIR   the M0 recording (~/idroid-m0/run1; never in git). Pipelines and function-constant values are read with
          smelt/tools/shader_needs.py's walk(); each specialised function goes through compiler/examples/census.rs
          (build: cd compiler && cargo build --offline --release --example census).
Output (stdout, Markdown): counts and refusal categories only. --raw prints the full refusal texts for local
inspection (they can name shader inputs: do not paste them into the repo).
"""
import argparse, collections, os, re, subprocess, sys
HERE = os.path.dirname(os.path.abspath(__file__)); ROOT = os.path.dirname(os.path.dirname(HERE))
sys.path.insert(0, os.path.join(ROOT, 'smelt', 'tools'))
import shader_needs as SN  # noqa: E402
BIN = os.path.join(ROOT, 'compiler', 'target', 'release', 'examples', 'census')


def category(stage, r):
    """Refusal text -> a short operation category (no names, no numbers)."""
    r = re.sub(r'`[^`]*`', '', r)
    m = re.search(r'texture form: ([^(]*)', r)
    if m:  # the coordinate source alone never decides a pass: merged (proposal of the pass analysis)
        f = re.sub(r', (coord from a varying|computed coord|no coord)$', '', m.group(1).strip().rstrip(','))
        return '%s: texture %s' % (stage, f)
    m = re.search(r'call to (air\.[\w.]+)', r)
    if m: return '%s: intrinsic %s' % (stage, re.sub(r'\.v\d+\w+$|\.[fi]\d+$', '', m.group(1)))
    rules = [
        (r'varying .* components: only float4', 'varying narrower than float4'),
        (r'extractvalue from Val', 'struct member of a call result'),
        (r'residency', 'texture residency member'),
        (r'pointer that is not a buffer', 'local pointer (alloca/threadgroup)'),
        (r'struct constant Null', 'null struct constant'),
        (r'undef or not a plain value', 'output undef / not plain'),
        (r'insertvalue', 'insertvalue'),
        (r'type Array', 'array type'),
        (r'GEP index that is not a 32-bit', 'GEP index not 32-bit'),
        (r'64-bit integer', '64-bit integer'),
        (r'scale \+ offset next to moved|scale \+ offset without|scale \+ offset of a half', 'attr * scale + offset beside other outputs (not captured)'),
        (r'ColorInput|in-place read', 'colour attachment input (in-place read)'),
        (r'Int\(16\)|Int\(8\)', '16/8-bit integers'),
        (r'Depth|PointSize', 'depth / point-size output'),
        (r'PointCoord', 'point coordinate input'),
        (r'not one of the blended programs proven', 'blended program not captured (saturate rule not confirmed)'),
        (r'colour state', 'colour state (format, blending, write mask) not captured'),
        (r'I8, lanes.*src_kind', 'conversion from u8'),
        (r'Convert \{', 'conversion'),
        (r'saturate', 'unsupported intrinsic call'),
        (r'air (decode|specialize)', 'AIR decode/specialise failed'),
        (r'a loop', 'control flow: loop'),
        (r'arm with a texture sample', 'control flow: branch with a texture sample'),
        (r'arm with discard', 'control flow: branch with discard'),
        (r'arm with memory', 'control flow: branch with memory access'),
        (r'arm with another call', 'control flow: branch with another call'),
        (r'switch on', 'control flow: switch'),
        (r'branch on a value refused above', 'control flow: branch on a value refused earlier'),
        (r'arms over the instruction limit', 'control flow: arms over the instruction limit'),
        (r'arm with a derivative', 'control flow: branch with a derivative'),
        (r'arm leaving other', 'control flow: arm returns / switches'),
        (r'no join|no single join|cyclic', 'control flow: no single join'),
        (r'join shared|not scalar', 'control flow: join shared with an outer branch'),
        (r'control flow|basic blocks', 'control flow: other branch shapes'),
        (r'sample|texture|get_null_texture', 'texture sampling'),
        (r'16-bit|half\) uniform|load of half|store of half', '16-bit memory'),
        (r'scale \+ offset from a second buffer', 'attr * scale + offset (cap22 pending)'),
        (r'buffer/uniform load in a vertex|uniform/buffer', 'vertex uniform/buffer load (non-M1)'),
        (r'matrix operand attribute at R', 'matrix from R0-R3 (position input)'),
        (r'computed outputs other than', 'computed output layout (e.g. matrix to position)'),
        (r'matrix', 'matrix form not captured'),
        (r'vertex ALU', 'vertex ALU (general rule not decoded)'),
        (r'output Color \{ target: [1-9]|output Colo', 'extra colour outputs'),
        (r'mixing moves and multiplies', 'mixed move/multiply channels'),
        (r'varyings: only one|\d+ varyings', 'several varyings'),
        (r'flat', 'flat varying'),
        (r'FragCoord|position', 'fragment position input'),
        (r'times a constant', 'varying times a constant'),
        (r'computed value|temporar', 'varying times a computed value'),
        (r'builtin', 'builtin input'),
        (r'call|intrinsic|air\.', 'unsupported intrinsic call'),
        (r'integer|i32|bitcast|Cast', 'integer / conversion ops'),
        (r'store', 'buffer store'),
        (r'select|Cmp|compare', 'select / compare'),
        (r'not in the vertex layout|attribute', 'attribute layout'),
    ]
    for pat, name in rules:
        if re.search(pat, r, re.I): return '%s: %s' % (stage, name)
    return '%s: other' % stage


def vertex_formats(run_dir):
    """-> {(vspec, fspec, colours): "loc=MTLVertexFormat,..."} from each pipeline's vertex descriptor (same keys as walk)."""
    import m0_census as mc
    out = {}
    for stem, files in mc.segments_of(os.path.join(run_dir, 'm0')).items():
        names, n, lib, fn = {}, 0, {}, {}
        for kind, p in mc.records(files):
            if kind == 1:
                n += 1; names[n] = bytes(p).decode('utf-8', 'replace'); continue
            if kind != 3: continue
            r = mc.Reader(p); sel = names.get(r.varint(), '?')
            if sel == 'm2v.write': continue
            recv, res = r.varint(), r.varint(); args = [r.value(names) for _ in range(r.varint())]
            if sel == 'newLibraryWithData:error:' and args and isinstance(args[0], tuple): lib[res] = args[0][1]
            elif sel.startswith('newLibraryWithSource'): lib[res] = 'source'
            elif sel.startswith('newFunctionWithName') and args and res:
                consts = []
                if len(args) > 1 and isinstance(args[1], list):
                    for c in args[1]:
                        if not isinstance(c, dict): continue
                        dt = c.get('dataType'); v = c.get('value') or []; size = SN.DT_SIZE.get(dt)
                        consts.append((c.get('index'), dt, bytes(v[:size] if size else v).hex()))
                fn[res] = (lib.get(recv, '?'), args[0], tuple(sorted(consts, key=lambda x: (x[0] is None, x[0]))))
            elif sel.startswith('newRenderPipelineState') and args and isinstance(args[0], dict) and res:
                d = args[0]; cols = []
                for item in d.get('colors') or []:
                    if isinstance(item, list) and len(item) == 2 and isinstance(item[1], dict):
                        c = item[1]
                        cols.append('c%s:%s%s' % (item[0], mc.fmt_name(c.get('pixelFormat')), '+blend' if c.get('blendingEnabled') else ''))
                vd = d.get('vertexDescriptor'); at = (vd or {}).get('attributes') if isinstance(vd, dict) else None
                fm = ','.join('%d=%d' % (x['attributeIndex'], x['format']) for x in at or [] if isinstance(x, dict) and x.get('format'))
                out[(fn.get(mc.obj(d.get('vertex'))), fn.get(mc.obj(d.get('fragment'))), ' '.join(cols))] = fm
    return out


def pass_uses(run_dir):
    """-> [(dead colour indices of the pass, {pso key used in it})] for every render pass (all frames). A colour
    attachment is dead in a pass when it has a texture, no store (dontCare) and no resolve (smelt-cmd
    passes::live_outputs; in-place reads are taken out by the caller)."""
    import m0_census as mc
    out = []

    class W(mc.Census):
        def __init__(self):
            super().__init__(); self.lib2, self.fn2, self.pso2, self.enc = {}, {}, {}, {}

        def call(self, sel, recv, result, args, answers):
            super().call(sel, recv, result, args, answers)
            if sel == 'newLibraryWithData:error:' and args and isinstance(args[0], tuple): self.lib2[result] = args[0][1]
            elif sel.startswith('newLibraryWithSource'): self.lib2[result] = 'source'
            elif sel.startswith('newFunctionWithName') and args and result:
                consts = []
                if len(args) > 1 and isinstance(args[1], list):
                    for c in args[1]:
                        if not isinstance(c, dict): continue
                        dt = c.get('dataType'); v = c.get('value') or []; size = SN.DT_SIZE.get(dt)
                        consts.append((c.get('index'), dt, bytes(v[:size] if size else v).hex()))
                self.fn2[result] = (self.lib2.get(recv, '?'), args[0], tuple(sorted(consts, key=lambda x: (x[0] is None, x[0]))))
            elif sel.startswith('newRenderPipelineState') and args and isinstance(args[0], dict) and result:
                d = args[0]; cols = []
                for item in d.get('colors') or []:
                    if isinstance(item, list) and len(item) == 2 and isinstance(item[1], dict):
                        c = item[1]
                        cols.append('c%s:%s%s' % (item[0], mc.fmt_name(c.get('pixelFormat')), '+blend' if c.get('blendingEnabled') else ''))
                self.pso2[result] = (self.fn2.get(mc.obj(d.get('vertex'))), self.fn2.get(mc.obj(d.get('fragment'))), ' '.join(cols))
            elif sel == 'renderCommandEncoderWithDescriptor:' and args and result:
                d = self.pass_desc.get(mc.obj(args[0])) or {'colors': {}}
                dead = {int(i) for i, c in d['colors'].items() if mc.obj(c.get('texture')) and c.get('storeAction', 0) == 0
                        and not mc.obj(c.get('resolveTexture'))}
                self.enc[result] = (dead, set())
            elif sel == 'setRenderPipelineState:' and recv in self.enc and args:
                k = self.pso2.get(mc.obj(args[0]))
                if k: self.enc[recv][1].add(k)
            elif sel == 'endEncoding' and recv in self.enc:
                out.append(self.enc.pop(recv))

    for stem, files in mc.segments_of(os.path.join(run_dir, 'm0')).items():
        W().feed(files)
    return out


BLEND = [('sourceRgbBlendFactor', 1), ('destinationRgbBlendFactor', 0), ('sourceAlphaBlendFactor', 1), ('destinationAlphaBlendFactor', 0),
         ('rgbBlendOperation', 0), ('alphaBlendOperation', 0)]     # Metal's defaults
PREMUL = '1,5,1,5,0,0'                                            # one, oneMinusSourceAlpha, add, for colour and alpha


def colour_states(run_dir, since):
    """-> {pso key of SN.walk: Counter {((index, format, write mask, 'off' or the six blend numbers), ...): binds}}. The walk's key
    says only that a target blends: pipelines with other factors or masks share it."""
    import m0_census as mc
    out = collections.defaultdict(collections.Counter)
    for stem, files in mc.segments_of(os.path.join(run_dir, 'm0')).items():
        names, n, frames, lib, fn, pso = {}, 0, 0, {}, {}, {}
        for kind, p in mc.records(files):
            if kind == 1:
                n += 1; names[n] = bytes(p).decode('utf-8', 'replace'); continue
            if kind != 3: continue
            r = mc.Reader(p); sel = names.get(r.varint(), '?')
            if sel == 'm2v.write': continue
            recv, res = r.varint(), r.varint(); args = [r.value(names) for _ in range(r.varint())]
            if sel == 'm2v.present': frames += 1
            elif sel == 'newLibraryWithData:error:' and args and isinstance(args[0], tuple): lib[res] = args[0][1]
            elif sel.startswith('newLibraryWithSource'): lib[res] = 'source'
            elif sel.startswith('newFunctionWithName') and args and res:
                consts = []
                if len(args) > 1 and isinstance(args[1], list):
                    for c in args[1]:
                        if not isinstance(c, dict): continue
                        dt = c.get('dataType'); v = c.get('value') or []; size = SN.DT_SIZE.get(dt)
                        consts.append((c.get('index'), dt, bytes(v[:size] if size else v).hex()))
                fn[res] = (lib.get(recv, '?'), args[0], tuple(sorted(consts, key=lambda x: (x[0] is None, x[0]))))
            elif sel.startswith('newRenderPipelineState') and args and isinstance(args[0], dict) and res:
                d = args[0]; cols, st = [], []
                for item in d.get('colors') or []:
                    if isinstance(item, list) and len(item) == 2 and isinstance(item[1], dict):
                        c = item[1]; f = mc.fmt_name(c.get('pixelFormat')); on = c.get('blendingEnabled')
                        cols.append('c%s:%s%s' % (item[0], f, '+blend' if on else ''))
                        st.append((int(item[0]), f, c.get('writeMask', 15), ','.join(str(c.get(k, v)) for k, v in BLEND) if on else 'off'))
                pso[res] = ((fn.get(mc.obj(d.get('vertex'))), fn.get(mc.obj(d.get('fragment'))), ' '.join(cols)), tuple(st))
            elif sel == 'setRenderPipelineState:' and args and frames >= since:
                k = pso.get(mc.obj(args[0]))
                if k: out[k[0]][k[1]] += 1
    return out

# what the command side can draw today (smelt-cmd passes.rs / draws.rs), checked after both functions compile
DRAW_FORMATS = {'BGRA8Unorm', 'RGBA8Unorm'}
IOS3_EXTRA = {(1, 'RGBA16Float'), (2, 'R32Float')}
VERTEX_HEADERS = {4, 5, 6, 8, 10, 12}  # draws::vertex_header (10: 0x08500050, 0f371b6)


# where the vendor keeps an 8-bit colour 0 in the tile, by the pipeline's formats (dynamic rendering; UICAP-NOTES section 2 and 8): seen
# lists only; any other list is tile word 9, which the compiler refuses by name
TILE_WORDS = {('BGRA8Unorm',): 0, ('RGBA8Unorm',): 0, ('BGRA8Unorm', 'RGBA16Float'): 2, ('BGRA8Unorm', 'RGBA16Float', 'R32Float'): 2,
              ('BGRA8Unorm', 'RG32Float', 'BGRA8Unorm'): 2}


def draw_refusals(cols, vout, pm=()):
    r = []
    for c in cols.split():
        fmt = c.split(':', 1)[1]
        if fmt.endswith('+blend'):
            # premultiplied over is measured for the packed-output write only (800076aa -> f4b234aa, TEXTURE-NOTES
            # 13.6; phone q6/q7/g3); our compiled programs write ALU results (8012686a family): not measured
            # pm2 (PHONE-RUNS.md 2026-12-18, PASS 1024/1024): our compiled premul over write (f4b22c6a) blends on BGRA8 with ISPA bit 25
            if int(c[1:c.index(':')]) not in pm: r.append('draw: blending not measured')
            fmt = fmt[:-6]
        # pm3 (PHONE-RUNS.md 2026-12-18, PASS 1024/1024): the iOS 3-target layout, c1 RGBA16Float and c2 R32Float memoryless
        # next to c0 BGRA8, with our premul-over draw writing c0 only
        if (int(c[1:c.index(':')]), fmt) in IOS3_EXTRA: continue
        if fmt not in DRAW_FORMATS: r.append('draw: target format %s not measured' % fmt)
    m = re.search(r'outputs=(\d+)', vout or '')
    if m and int(m.group(1)) not in VERTEX_HEADERS: r.append('draw: %s vertex outputs (no vertex header)' % m.group(1))
    return sorted(set(r))


def walk_queue(run_dir, since, until, queues, list_only=False):
    """Like SN.walk, but only binds of encoders whose command queue is in `queues` (the trace has one device and one
    stream; the queue is the only per-client handle: a command buffer's `commandBuffer` call has the queue as receiver,
    m2v.split/m2v.part continuations are followed up to it) and frames since <= f < until.
    list_only -> {queue: [binds, encoders, first frame, last frame]} over all frames instead."""
    import m0_census as mc
    uses = collections.Counter(); unresolved = collections.Counter(); info = {}
    for stem, files in mc.segments_of(os.path.join(run_dir, 'm0')).items():
        names, n, frames, lib, fn, pso, resby, encq = {}, 0, 0, {}, {}, {}, {}, {}

        def queue_of(x):
            for _ in range(20):
                s = resby.get(x)
                if not s: return None
                if s[0] == 'commandBuffer': return s[1]
                x = s[1]
        for kind, p in mc.records(files):
            if kind == 1:
                n += 1; names[n] = bytes(p).decode('utf-8', 'replace'); continue
            if kind != 3: continue
            r = mc.Reader(p); sel = names.get(r.varint(), '?')
            if sel == 'm2v.write': continue
            recv, res = r.varint(), r.varint(); args = [r.value(names) for _ in range(r.varint())]
            if res: resby[res] = (sel, recv)
            if sel == 'm2v.present': frames += 1
            elif sel == 'newLibraryWithData:error:' and args and isinstance(args[0], tuple): lib[res] = args[0][1]
            elif sel.startswith('newLibraryWithSource'): lib[res] = 'source'
            elif sel.startswith('newFunctionWithName') and args and res:
                consts = []
                if len(args) > 1 and isinstance(args[1], list):
                    for c in args[1]:
                        if not isinstance(c, dict): continue
                        dt = c.get('dataType'); v = c.get('value') or []; size = SN.DT_SIZE.get(dt)
                        consts.append((c.get('index'), dt, bytes(v[:size] if size else v).hex()))
                fn[res] = (lib.get(recv, '?'), args[0], tuple(sorted(consts, key=lambda x: (x[0] is None, x[0]))))
            elif sel.startswith('newRenderPipelineState') and args and isinstance(args[0], dict) and res:
                d = args[0]; cols = []
                for item in d.get('colors') or []:
                    if isinstance(item, list) and len(item) == 2 and isinstance(item[1], dict):
                        c = item[1]
                        cols.append('c%s:%s%s' % (item[0], mc.fmt_name(c.get('pixelFormat')), '+blend' if c.get('blendingEnabled') else ''))
                pso[res] = (fn.get(mc.obj(d.get('vertex'))), fn.get(mc.obj(d.get('fragment'))), ' '.join(cols))
            elif sel.startswith('renderCommandEncoder') and res: encq[res] = queue_of(recv)
            elif sel == 'setRenderPipelineState:' and args and recv in encq:
                q = encq[recv]
                if list_only:
                    i = info.setdefault(q, [0, 0, frames, frames]); i[0] += 1; i[3] = frames
                elif q in queues and since <= frames < until:
                    k = pso.get(mc.obj(args[0]))
                    if k is None: unresolved['pso'] += 1
                    else: uses[k] += 1
    return info if list_only else (uses, unresolved)


def main():
    ap = argparse.ArgumentParser(); ap.add_argument('run_dir'); ap.add_argument('--since-frame', type=int, default=1245)
    ap.add_argument('--until-frame', type=int, default=1 << 60, help='with --queue: stop before this frame')
    ap.add_argument('--queue', type=int, action='append', help='only binds of this Metal command queue id (repeatable); '
                    'the render server (backboardd) is the queue with most binds, see --list-queues')
    ap.add_argument('--list-queues', action='store_true', help='binds per command queue (all frames), then exit')
    ap.add_argument('--pipelines', action='store_true', help='also list each pipeline with its binds and refusals (names of functions only)')
    ap.add_argument('--vertex', action='store_true', help='only the vertex functions: binds, constants that are not 0, varyings the fragment reads, verdict')
    ap.add_argument('--raw', action='store_true'); a = ap.parse_args(); a.no_state = bool(os.environ.get('CENSUS_NOSTATE'))
    if a.list_queues:
        for q, (b, e, f0, f1) in sorted(walk_queue(a.run_dir, 0, 0, (), True).items(), key=lambda x: -x[1][0]): print('queue %s: %d binds, frames %d-%d' % (q, b, f0, f1))
        return
    uses, unresolved = SN.walk(a.run_dir, a.since_frame) if not a.queue else walk_queue(a.run_dir, a.since_frame, a.until_frame, set(a.queue))
    vfmt = vertex_formats(a.run_dir)
    cache = {}

    keys = {}

    def frag_keys(spec):
        # the varying keys a fragment function reads (lowering + optimise; empty when it does not lower)
        if not spec or spec[0] in ('?', 'source') or os.environ.get('CENSUS_NOLIVE'): return None
        if spec not in keys:
            blob = os.path.join(a.run_dir, 'blobs', spec[0])
            cargs = ['%d:%d:%s' % c for c in spec[2] if c[0] is not None and c[1] is not None]
            r = subprocess.run([BIN, blob, spec[1]] + cargs, capture_output=True, text=True, timeout=600, stdin=subprocess.DEVNULL, env=dict(os.environ, CENSUS_KEYS='1'))
            m = re.search(r'^KEYS (.*)$', r.stderr, re.M)
            keys[spec] = m.group(1) if m else None
        return keys[spec]

    def colour_in(spec):
        # colour targets the fragment reads in place, from the entry's AIR metadata (census.rs CENSUS_RTIN; agrees
        # with the lowered ColorIn on every fragment that lowers); unknown (no blob, index by constant) = all read
        if not spec or spec[0] in ('?', 'source'): return set(range(8))
        if ('ci', spec) not in keys:
            blob = os.path.join(a.run_dir, 'blobs', spec[0])
            cargs = ['%d:%d:%s' % c for c in spec[2] if c[0] is not None and c[1] is not None]
            r = subprocess.run([BIN, blob, spec[1]] + cargs, capture_output=True, text=True, timeout=600, stdin=subprocess.DEVNULL, env=dict(os.environ, CENSUS_RTIN='1'))
            m = re.search(r'^RTIN (.*)$', r.stderr, re.M)
            keys[('ci', spec)] = set(range(8)) if not m or '?' in m.group(1) else {int(x) for x in m.group(1).split(',') if x}
        return keys[('ci', spec)]

    # colour targets dead in every pass a pipeline is used in (none when CENSUS_ALLCOLS is set)
    deadcols = {}
    if not os.environ.get('CENSUS_ALLCOLS'):
        for dead, ks in pass_uses(a.run_dir):
            read = set().union(*[colour_in(k[1]) for k in ks]) if ks else set()
            for k in ks:
                deadcols[k] = deadcols.get(k, dead - read) & (dead - read)

    def one(spec, stage, fm='', live=None, dead='', c0=''):
        if not spec or spec[0] in ('?', 'source'): return False, ['%s: no library blob (source or unknown library)' % stage], ''
        if (spec, fm, live, dead, c0) not in cache:
            blob = os.path.join(a.run_dir, 'blobs', spec[0])
            cargs = ['%d:%d:%s' % c for c in spec[2] if c[0] is not None and c[1] is not None]
            env = dict(os.environ, CENSUS_VFMT=fm)
            if live is not None: env['CENSUS_LIVE'] = live
            if dead: env['CENSUS_DEADCOL'] = dead
            if c0: env['CENSUS_C0'] = c0
            out = subprocess.run([BIN, blob, spec[1]] + cargs, capture_output=True, text=True, timeout=600, stdin=subprocess.DEVNULL, env=env).stdout.strip()
            if out.startswith('ACCEPT'): cache[(spec, fm, live, dead, c0)] = (True, None, out)
            else:
                parts = out.split(' ', 2) + ['', '']
                cats = sorted({category(stage, x) for x in parts[2].split(' ;; ')}, key=lambda c: parts[2].find(c))
                cache[(spec, fm, live, dead, c0)] = (False, cats, parts[2])
        return cache[(spec, fm, live, dead, c0)]

    if a.vertex:
        rows = collections.Counter()
        for (v, f, cols), n in uses.items():
            live = frag_keys(f)
            ok, cats, _ = one(v, 'vertex', vfmt.get((v, f, cols), ''), live)
            on = ','.join('%d=%s' % (c[0], c[2]) for c in v[2] if c[2] and c[2].strip('0')) if v else ''
            rows[(v[1] if v else '?', on, '?' if live is None else ' '.join(sorted(live.split('|'))), 'compiles' if ok else '; '.join(cats))] += n
        total = sum(rows.values())
        print('binds: %d; vertex function compiles: %d = %.1f %%' % (total, *(lambda k: (k, 100.0 * k / total))(sum(n for r, n in rows.items() if r[3] == 'compiles'))))
        for r, n in rows.most_common(): print('VERT %d %.1f %% | %s | %s | %s | %s' % (n, 100.0 * n / total, *r))
        return

    # one row per pipeline and colour state (CENSUS_NOSTATE: colour 0 taken as unblended, the count before 2026-12-22)
    states = colour_states(a.run_dir, a.since_frame) if not a.queue else {}
    split = [((v, f, cols), n, None) for (v, f, cols), n in uses.items()] if a.queue else [(k, n, st) for k, c in states.items() for st, n in c.items()]
    if not a.queue and sum(n for _, n, _ in split) != sum(uses.values()): raise SystemExit('colour states: binds differ from the walk')
    total = sum(uses.values()); acc = 0; first = collections.Counter(); allr = collections.Counter(); per = []; by_state = collections.Counter()
    compiled = factor = 0
    for (v, f, cols), n, st in split:
        dc = sorted(deadcols.get((v, f, cols), set()))
        s0 = next((x for x in st or () if x[0] == 0), None)
        c0 = '%s;%d;%s;%d' % (*s0[1:], TILE_WORDS.get(tuple(x[1] for x in sorted(st)), 9)) if s0 and s0[1] in DRAW_FORMATS and not a.no_state else ''
        if s0 and s0[2] == 0: c0 = ''                            # colour 0 not written: the fragment's own outputs decide
        rv, rf = one(v, 'vertex', vfmt.get((v, f, cols), ''), frag_keys(f)), one(f, 'fragment', dead=','.join(map(str, dc)), c0=c0)
        cols = ' '.join(c for c in cols.split() if int(c[1:c.index(':')]) not in dc)
        pm = {x[0] for x in st or () if x[3] == PREMUL and x[2] == 15}
        reasons = [c for x in (rv, rf) if not x[0] for c in x[1]]
        if not reasons: compiled += n
        # draw refusals always (formats and blending do not depend on compiling; the vertex output count only
        # when the vertex function was accepted)
        reasons = reasons + [d for d in draw_refusals(cols, rv[2] if rv[0] else '', pm) if d not in reasons]
        per.append((n, reasons))
        if not reasons:
            factor += n * any(c[0] == 42 and c[2][:2] == '01' for c in f[2] if f[1] == 'fixed_frag_lph_cph') if f else 0
            acc += n; by_state['no colour 0' if not s0 else 'colour 0 %s, write mask %d, blending %s' % (s0[1], s0[2], {'off': 'off', PREMUL: 'premultiplied over'}.get(s0[3], s0[3]))] += n
        else: first[reasons[0]] += n
        for r in set(reasons): allr[r] += n
    if a.pipelines:
        for (n, r), ((v, f, cols), _, st) in sorted(zip(per, split), key=lambda x: -x[0][0]):
            print('PIPE %d | %s + %s | %s | %s' % (n, v[1] if v else '?', f[1] if f else '?', cols, '; '.join(r) or 'drawable'))
    if a.raw:
        for (spec, _, _, _, _), (ok, cat, raw) in cache.items(): print(spec[1], 'ACCEPT' if ok else ' + '.join(cat) + ' | ' + raw)
        return
    w = print
    w('binds counted: %d over %d specialised pipeline states (%d binds with an unresolved pipeline not counted)' % (total, len(uses), sum(unresolved.values())))
    w('compiles (both functions): %d binds = %.1f %%' % (compiled, 100.0 * compiled / total))
    w('drawable today (compiles, and target formats, blending and vertex output count measured): %d binds = %.1f %%, %d of %d pipeline states\n' % (acc, 100.0 * acc / total, sum(1 for n, r in per if not r), len(per)))
    for k, n in by_state.most_common(): w('- %s: %d binds = %.1f %%' % (k, n, 100.0 * n / total))
    w('\nThis share describes the display state of the recording: of these binds %d (%.1f %% of all) are fixed_frag_lph_cph with function constant 42 on (a half factor for the whole display), '
      '%d (%.1f %%) are not. Live passes have had it off and on (both4, 2026-12-23).' % (factor, 100.0 * factor / total, acc - factor, 100.0 * (acc - factor) / total))
    w('')
    w('| refusal category | binds (first refusal) | % | binds (any refusal) | % |'); w('|---|---|---|---|---|')
    for k, n in allr.most_common():
        w('| %s | %d | %.1f | %d | %.1f |' % (k, first[k], 100.0 * first[k] / total, n, 100.0 * n / total))
    w('\nIf solved (a pipeline counts once none of its refusals is left):\n')
    w('| category solved | alone: binds accepted | % | cumulative (this and all above) | % |'); w('|---|---|---|---|---|')
    done = set()
    for k, _ in allr.most_common(10):
        alone = acc + sum(n for n, r in per if r and set(r) <= {k})
        done.add(k); cum = acc + sum(n for n, r in per if r and set(r) <= done)
        w('| %s | %d | %.1f | %d | %.1f |' % (k, alone, 100.0 * alone / total, cum, 100.0 * cum / total))
    # Full refusal set per pipeline: all lowering refusals of both functions (collect mode) + draw refusals. A selection
    # refusal shows only once lowering passes, so a set can still grow when its features are solved.
    sets = collections.Counter()
    for n, r in per:
        if r: sets[frozenset(r)] += n
    w('\nSmallest feature sets that make whole pipelines drawable (a set unlocks every pipeline whose full refusal set')
    w('is inside it; sets of up to 3 features, ranked by binds unlocked; selection refusals behind lowering ones unseen):\n')
    w('| features to solve | n | binds unlocked | % | pipeline states |'); w('|---|---|---|---|---|')
    cand = {S for S in sets if len(S) <= 3}
    rows = []
    for S in cand:
        b = sum(m for T, m in sets.items() if T <= S); k = sum(1 for nn, r in per if r and set(r) <= S)
        rows.append((b, -len(S), sorted(S), k))
    for b, l, S, k in sorted(rows, reverse=True)[:10]:
        w('| %s | %d | %d | %.1f | %d |' % (' + '.join(S), -l, b, 100.0 * b / total, k))


if __name__ == '__main__':
    main()
