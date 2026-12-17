#!/usr/bin/env python3
"""Share of render passes, draws and frames Smelt could take whole (INTEGRATION-NOTES.md, section 3).

usage: pass_share.py RUN_DIR [--since-frame 1245] [--accepted FILE]
RUN_DIR   the M0 recording (~/idroid-m0/run1; never in git).
A pipeline is accepted when compiler/tools/census.py's compiler (compiler/examples/census.rs) accepts both functions,
or, in a scenario, when every refusal category it still has is in the scenario's "solved" set (census.category()).
A pass qualifies when every pipeline bound in it is accepted (passes without draws qualify: no shader).
A frame (present to present) qualifies when all its passes qualify. --accepted FILE: one spec id per line
(shader_needs.spec_id of vertex and fragment spec) added to today's accepted set, for hand-made lists.
Prints counts only (no names, no shader data).
"""
import argparse, collections, os, subprocess, sys
HERE = os.path.dirname(os.path.abspath(__file__)); ROOT = os.path.dirname(os.path.dirname(HERE))
sys.path.insert(0, HERE); sys.path.insert(0, os.path.join(ROOT, 'compiler', 'tools'))
import m0_census as mc  # noqa: E402
import shader_needs as SN  # noqa: E402
import census as CE  # noqa: E402

TEX = 'fragment: texture'
SCENARIOS = [  # IOS-SHADER-NEEDS.md order; each adds to the one before
    ('today', lambda c: False),
    ('+ matrix + second uniform buffer', lambda c: c in ('vertex: vertex uniform/buffer load (non-M1)', 'vertex: matrix form not captured',
                                                         'vertex: matrix from R0-R3 (position input)', 'vertex: computed output layout (e.g. matrix to position)')),
    ('+ texture sampling', lambda c: c.startswith(TEX) or c == 'fragment: texture sampling'),
    ('+ tile reads', lambda c: c == 'fragment: colour attachment input (in-place read)'),
    ('+ saturate (unsupported intrinsic call)', lambda c: c == 'fragment: unsupported intrinsic call'),
    ('+ branches, 16/8-bit ints, 16-bit memory (all but "other")', lambda c: c.split(': ', 1)[1] in (
        'control flow (branches)', '16/8-bit integers', '16-bit memory', 'integer / conversion ops')),
]


def walk(run_dir, since):
    """-> list of frames; a frame is a list of passes; a pass = (draws, set of pso keys bound)."""
    frames_out = []
    for stem, files in sorted(mc.segments_of(os.path.join(run_dir, 'm0')).items()):
        names, n, frames = {}, 0, 0
        lib, fn, pso, open_enc = {}, {}, {}, {}
        cur = []
        for kind, p in mc.records(files):
            if kind == 1:
                n += 1; names[n] = bytes(p).decode('utf-8', 'replace'); continue
            if kind != 3: continue
            r = mc.Reader(p); sel = names.get(r.varint(), '?')
            if sel == 'm2v.write': continue
            recv, res = r.varint(), r.varint()
            args = [r.value(names) for _ in range(r.varint())]
            if sel == 'm2v.present':
                if frames >= since: frames_out.append(cur)
                cur = []; frames += 1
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
                        c = item[1]; cols.append('c%s:%s%s' % (item[0], mc.fmt_name(c.get('pixelFormat')), '+blend' if c.get('blendingEnabled') else ''))
                pso[res] = (fn.get(mc.obj(d.get('vertex'))), fn.get(mc.obj(d.get('fragment'))), ' '.join(cols))
            elif sel == 'renderCommandEncoderWithDescriptor:' and res:
                open_enc[res] = [0, set()]
            elif recv in open_enc:
                e = open_enc[recv]
                if sel == 'setRenderPipelineState:' and args: e[1].add(pso.get(mc.obj(args[0]), 'unresolved'))
                elif sel.startswith('draw'): e[0] += 1
                elif sel == 'endEncoding':
                    cur.append((e[0], frozenset(e[1]))); del open_enc[recv]
    return frames_out


def main():
    ap = argparse.ArgumentParser(); ap.add_argument('run_dir'); ap.add_argument('--since-frame', type=int, default=1245)
    ap.add_argument('--accepted'); a = ap.parse_args()
    frames = walk(a.run_dir, a.since_frame)
    keys = {k for f in frames for _, ks in f for k in ks}
    cache = {}

    def refusals(spec, stage):
        if not spec or spec[0] in ('?', 'source'): return ['%s: no library blob' % stage]
        if spec not in cache:
            blob = os.path.join(a.run_dir, 'blobs', spec[0])
            cargs = ['%d:%d:%s' % c for c in spec[2] if c[0] is not None and c[1] is not None]
            out = subprocess.run([CE.BIN, blob, spec[1]] + cargs, capture_output=True, text=True, timeout=600,
                                 stdin=subprocess.DEVNULL).stdout.strip()
            cache[spec] = [] if out.startswith('ACCEPT') else sorted({CE.category(stage, x) for x in (out.split(' ', 2) + ['', ''])[2].split(' ;; ')})
        return cache[spec]

    extra = set(open(a.accepted).read().split()) if a.accepted else set()
    reasons = {}
    for k in keys:
        if k == 'unresolved': reasons[k] = ['unresolved pipeline']; continue
        if SN.spec_id(k[0]) in extra and SN.spec_id(k[1]) in extra: reasons[k] = []; continue
        reasons[k] = refusals(k[0], 'vertex') + refusals(k[1], 'fragment')
    passes = [p for f in frames for p in f]
    tp, td, tf = len(passes), sum(d for d, _ in passes), len(frames)
    nodraw = sum(1 for d, _ in passes if d == 0)
    print('frames %d (from frame %d), render passes %d (%d without draws), draws %d, specialised pipelines %d\n'
          % (tf, a.since_frame, tp, nodraw, td, len(keys)))
    print('| scenario (cumulative) | pipelines | passes | % | draws in those passes | % | frames all-Smelt | % |')
    print('|---|---|---|---|---|---|---|---|')
    tests = []
    for name, t in SCENARIOS:
        tests.append(t)
        ok = {k for k in keys if all(any(tt(c) for tt in tests) for c in reasons[k])}
        good = lambda p: p[1] <= ok
        gp = [p for p in passes if good(p)]
        gf = sum(1 for f in frames if all(good(p) for p in f))
        print('| %s | %d | %d | %.1f | %d | %.1f | %d | %.1f |' % (name, len(ok), len(gp), 100.0 * len(gp) / tp,
              sum(d for d, _ in gp), 100.0 * sum(d for d, _ in gp) / max(td, 1), gf, 100.0 * gf / max(tf, 1)))
    left = collections.Counter()
    for p in passes:
        for c in {c for k in p[1] for c in reasons[k] if not any(tt(c) for tt in tests)}: left[c] += 1
    print('\nAfter the last scenario, categories still blocking (passes that have it):\n')
    print('| category | passes | % |'); print('|---|---|---|')
    for c, n in left.most_common(): print('| %s | %d | %.1f |' % (c, n, 100.0 * n / tp))


if __name__ == '__main__':
    main()
