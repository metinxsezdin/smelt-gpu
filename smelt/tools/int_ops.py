#!/usr/bin/env python3
"""8/16-bit integer operations in the iOS shaders, by operation and operand source (INTEGRATION-NOTES 3e).

usage: int_ops.py RUN_DIR --airdump BIN --work DIR [--since-frame 1245]
Each specialised function of the recording is dumped with airdump (shader_needs.dump, IR text under --work, never in git).
An instruction counts when its result or an operand has type i8/i16 (scalar or vector). An operand defined by such an instruction also makes it count (zext %x to i32).
Classes: shift (shl lshr
ashr), mask (and or xor), add (add sub), multiply (mul), compare (icmp), convert (zext sext trunc *itofp fpto*),
bit reinterpret (bitcast), extract/insert (extractelement insertelement shufflevector), 8/16-bit load, store,
min/max/other call, select/phi.
Operand sources: literal (a number or a constant cN), argument (%aN: stage input / attribute / varying), buffer load
(defined by a load), computed (anything else). Counts only on stdout: functions, pipelines, binds, passes.
"""
import argparse, collections, os, re, sys
HERE = os.path.dirname(os.path.abspath(__file__)); sys.path.insert(0, HERE)
import shader_needs as SN  # noqa: E402
import pass_greedy as PG  # noqa: E402
import m0_census as mc  # noqa: E402

NARROW = re.compile(r'(?<![%\w])i(8|16)\b')
CLASS = [('shift', ('shl', 'lshr', 'ashr')), ('mask', ('and', 'or', 'xor')), ('add', ('add', 'sub')), ('multiply', ('mul',)),
         ('compare', ('icmp',)), ('convert', ('zext', 'sext', 'trunc', 'uitofp', 'sitofp', 'fptoui', 'fptosi')),
         ('bit reinterpret', ('bitcast',)), ('extract/insert', ('extractelement', 'insertelement', 'shufflevector')),
         ('8/16-bit load', ('load',)), ('store', ('store',)), ('select/phi', ('select', 'phi')), ('min/max/other call', ('call', 'tail'))]
OPC = {o: c for c, os_ in CLASS for o in os_}
INST = re.compile(r'^\s*(%[\w.]+)\s*=\s*(\w+)\s+(.*)$')


def analyse(path):
    """-> {class: Counter(source)} for one function's IR text."""
    defs, out = {}, collections.defaultdict(collections.Counter)
    lines = open(path, errors='replace').read().splitlines()
    narrow = set()
    for l in lines:
        m = INST.match(l)
        if m:
            defs[m.group(1)] = m.group(2)
            if NARROW.search(re.sub(r'\[air [^\]]*\]', '', m.group(3))) and m.group(2) not in ('getelementptr',): narrow.add(m.group(1))
    for l in lines:
        m = INST.match(l)
        op, rest = (m.group(2), m.group(3)) if m else ((l.split() or [''])[0], l)
        if op == 'tail': op = 'call'
        if op not in OPC or not (NARROW.search(rest) or any(t in narrow for t in re.findall(r'%[\w.]+', rest))): continue
        if op == 'call' and 'Texture' in rest: continue  # texture call returning a struct with an i8 member
        cls = OPC[op]
        body = re.sub(r'\[air [^\]]*\]', '', rest)
        srcs = set()
        for t in re.findall(r'%[\w.]+|\bc\d+\b|(?<![\w%])-?\d+\b|zeroinitializer', body):
            if t.startswith('%a'): srcs.add('argument')
            elif t.startswith('%'):
                srcs.add('buffer load' if defs.get(t) == 'load' else 'computed')
            elif cls != 'shift' or True: srcs.add('literal')
        for s in srcs or {'none'}: out[cls][s] += 1
        out[cls]['_n'] += 1
    return out


def main():
    ap = argparse.ArgumentParser(); ap.add_argument('run_dir'); ap.add_argument('--airdump', required=True); ap.add_argument('--work', required=True)
    ap.add_argument('--since-frame', type=int, default=1245); a = ap.parse_args()
    uses, _ = SN.walk(a.run_dir, a.since_frame)
    fn = {}
    for k in uses:
        for st, s in (('vertex', k[0]), ('fragment', k[1])):
            if s and s[0] not in ('?', 'source') and (st, s) not in fn:
                fn[(st, s)] = analyse(SN.dump(s, a.airdump, a.run_dir, a.work))
    W = PG.Walk(a.since_frame); frames = []
    for stem, files in sorted(mc.segments_of(os.path.join(a.run_dir, 'm0')).items()):
        sub = PG.Walk(a.since_frame); sub.feed(files); frames += sub.out_frames
    passes = [e['psos'] for f in frames for e in f]
    tb, tp = sum(uses.values()), len(passes)
    classes = [c for c, _ in CLASS]
    for st in ('vertex', 'fragment'):
        print('\n%s stage: binds %d, passes %d\n' % (st, tb, tp))
        print('| operation | functions | pipelines | binds | % | passes | % | instructions | operand sources (instructions) |')
        print('|---|---|---|---|---|---|---|---|---|')
        for c in classes:
            fs = {s for (stg, s), r in fn.items() if stg == st and c in r}
            ks = {k for k in uses if (k[0] if st == 'vertex' else k[1]) in fs}
            b = sum(uses[k] for k in ks); p = sum(1 for ps in passes if ps & ks)
            n = sum(r[c]['_n'] for (stg, s), r in fn.items() if stg == st and c in r)
            src = collections.Counter()
            for (stg, s), r in fn.items():
                if stg == st and c in r: src.update({k: v for k, v in r[c].items() if k != '_n'})
            print('| %s | %d | %d | %d | %.1f | %d | %.1f | %d | %s |' % (c, len(fs), len(ks), b, 100.0 * b / tb, p, 100.0 * p / tp, n,
                  ', '.join('%s %d' % kv for kv in src.most_common()) or '-'))


if __name__ == '__main__':
    main()
