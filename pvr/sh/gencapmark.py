#!/usr/bin/env python3
"""Capture package capmark: iOS's copy (4d2ac5) and shape (3f294e) in the forms of capcopy and capfull that lost a rounding, word for word the same GLSL, with the mark NoContraction on every conversion
between floats, as iOS's modules have it (spvmark.py; capblur3 is the same question for the blur). Compile only.
usage: gencapmark.py OUTDIR         writes the package        gencapmark.py read OUTDIR      the bar of pred.txt        gencapmark.py known      the count on programs that are there already"""
import hashlib, inspect, json, os, subprocess, sys   # inspect first: the tools folder has a dis.py
HERE = os.path.dirname(os.path.abspath(__file__)); sys.path[:0] = [HERE, os.path.join(HERE, '..', 'tools', 'learn'), os.path.join(HERE, '..', 'tools')]
import gencapcopy as cc
from spvmark import mark
P = os.environ['PVRSP']; sha = lambda p: hashlib.sha256(open(p, 'rb').read()).hexdigest()
FORMS = [('capcopy', 'cp_all_n'), ('capcopy', 'rr_all_f_c'), ('capfull', 'copy_full'), ('capfull', 'shape_full')]


def dump(p):
    import frag_fields as FF
    B = FF.load_dump(p); at = FF.usc(FF.words(B, 0xda0001d780, 2)[0]); w = next(w for w in (FF.words(B, at, k) for k in range(1024, 0, -8)) if w); return list(w[:w.index(0x8000031c) + 1])


def between(words):
    """how many colours stand as a half between two calculations: products written as a half that a later calculation reads as a half, in its register or in the place it is handed on in, before both are
    written anew. Each half is counted once. Arms behind jumps are read in the order they stand in"""
    import matrun as m
    G = m.groups(words); D = []; n = 0
    for g in G:
        try: D.append(m.dec(g) if m.isf(g) else None)
        except m.No: D.append(None)
    parts = lambda t: {'lo', 'hi'} if t in ('x2', 'f32') else {t}
    for i, d in enumerate(D):
        if not d or d['op'] != 'mul' or 'D' not in d or d['D'][1] == 'f32': continue
        left = parts(d['D'][1]); at = {('I' if 'fwd' in d else 'R', d['D'][0]): set(left)}
        if d.get('hand') == 'D': at['I', d['place']] = set(left)
        for e in D[i + 1:]:
            if not e: continue
            for q in 'ABC':
                if q in e and tuple(e[q][:2]) in at and e[q][2] != 'f32': hit = left & at[tuple(e[q][:2])] & parts(e[q][2]); n += len(hit); left -= hit
            new = [(('I' if 'fwd' in e else 'R', e['D'][0]), parts(e['D'][1]))] if 'D' in e else []; new += [(('I', e['place']), {'lo', 'hi'})] if e.get('hand') else []
            for k, x in new:
                if k in at: at[k] -= x
            if not left or not any(at.values()): break
    return n


def live(k): l = next(l for l in open(P + '/hybrid/vert/livefrag/matrix.tsv') if l.startswith(k)); return [int(x, 16) for x in l.rstrip('\n').split('\t')[3].split()]


def known():
    for k in ('4d2ac5', '3f294e'): print('live %s: %d' % (k, between(live(k))))
    for d, n in [('capkeep', 'cp_k1'), ('capkeep', 'rr_k1'), *FORMS]: print('%s %s: %d' % (d, n, between(dump('%s/%s/out/%s.va.ta3d' % (P, d, n)))))


PRED = """Frozen before the run.
CONTROLS: ctl_all has, word for word, the program capmat's `all` has; and each of the four forms WITHOUT marks has the program it has in capcopy or capfull. If one has not, nothing is said of its function.
WHAT IS ASKED: the four forms are iOS's copy and shape as capcopy and capfull wrote them, and each lost one rounding: the one between the two products of a colour. Does the mark NoContraction on every
  conversion between floats, as iOS's modules have it, keep it? Their GLSL is the same, letter for letter; the marks are set in the SPIR-V behind glslc.
THE COUNT that decides, by `between` in gencapmark.py: how many colours stand as a half between two calculations. On programs that were there before this package:
%(known)s
SHOWN, for each function by itself, only if both hold: both its forms WITH the marks have 3; both WITHOUT have 0 (the counter-test: the same module with the marks left out).
NOT SHOWN otherwise; one of the two forms alone is told, and shows nothing.
EXPECTED: shown for both.
WHAT 3 DOES NOT SAY: that a form is iOS's function. For that the whole expressions are compared with the live programs' (symrun.py; the shape as in symshape.py), which is done afterwards and reported by
  itself; until then no picture's reference is taken from here.
THE READER AND WHAT IT STANDS ON:
%(reader)s
"""
READER = [os.path.join(HERE, f) for f in ('gencapmark.py', 'spvmark.py', '../tools/learn/matrun.py', '../tools/learn/fdec.py')]


def main(d):
    import contextlib, glob, io
    cc.keep(); ctl = dict(cc.S[0]); L = [ctl]; val = glob.glob(os.path.expanduser('~/Android/sdk/ndk/29.0.14206865/shader-tools/*/spirv-val'))[0]
    for q, n in FORMS: x = next(x for x in json.load(open('%s/%s/spec.json' % (P, q))) if x['name'] == n); L += [x, dict(x, name=n + '_mark')]
    t = io.StringIO()
    with contextlib.redirect_stdout(t): known()
    cc.shaders = lambda: L; cc.PRED = PRED % {'known': ''.join('  %s\n' % l for l in t.getvalue().strip().split('\n')).rstrip('\n'), 'reader': '\n'.join('  %s  %s' % (sha(p), os.path.basename(p)) for p in READER)}
    cc.README = cc.README.replace('gencapcopy.py', 'gencapmark.py').replace('capcopy', 'capmark').replace('New here: push', 'The marks of four of our own modules are set behind glslc: push/tex holds other modules than src makes (their sums stand in pred.txt).\nThe tool: push').replace('Needs dynamicRenderingLocalRead,', 'Needs 16-bit storage in storage buffers, dynamicRenderingLocalRead,')
    cc.main(d); d = os.path.abspath(d); note = []
    for _, n in FORMS:
        a, b = ('%s/push/tex/%s/tri.frag.spv' % (d, x) for x in (n, n + '_mark')); x = open(a, 'rb').read(); assert x == open(b, 'rb').read(); y, k = mark(x, 'c'); assert k and mark(y, '0')[0] == mark(x, '0')[0]
        open(b, 'wb').write(y); subprocess.run([val, '--target-env', 'vulkan1.1', b], check=True); note.append('MODULE %s_mark %s, %d marks; without them %s' % (n, sha(b), k, sha(a)))
    open(d + '/pred.txt', 'a').write('\n'.join(note) + '\n'); open(d + '/pred.sha256', 'w').write('%s  pred.txt\n' % sha(d + '/pred.txt')); print(open(d + '/pred.sha256').read().strip())


def read(d):
    t = open(d + '/pred.txt').read()
    if open(d + '/pred.sha256').read().split()[0] != sha(d + '/pred.txt'): raise SystemExit('pred.txt is not the frozen one')
    if any(sha(p) not in t for p in READER): raise SystemExit('the reader is not the frozen one')
    out = d + '/out/%s.va.ta3d'; w = {n: dump(out % n) for n in ['ctl_all'] + [n + m for _, n in FORMS for m in ('', '_mark')]}; import learn
    ctl = w['ctl_all'] == [x for g in learn.program(P + '/capmat/out/all.va.ta3d') for x in g]; print('CONTROL ctl_all word for word: %s' % ctl)
    for name, k in (('the copy, 4d2ac5', (0, 2)), ('the shape, 3f294e', (1, 3))):
        same = [w[FORMS[i][1]] == dump('%s/%s/out/%s.va.ta3d' % (P, *FORMS[i])) for i in k]; a = [between(w[FORMS[i][1] + '_mark']) for i in k]; b = [between(w[FORMS[i][1]]) for i in k]
        print('%s: %s: with the marks %s, without %s; the ones without are the old programs %s' % (name, 'NOTHING IS SAID' if not ctl or not all(same) else 'SHOWN' if a == [3, 3] and b == [0, 0] else 'NOT SHOWN', a, b, same))
    return 0


if __name__ == '__main__':
    A = sys.argv[1:]
    if A == ['known']: known()
    elif len(A) == 2 and A[0] == 'read': sys.exit(read(os.path.abspath(A[1])))
    elif len(A) == 1 and A[0] != 'read': main(A[0])
    else: raise SystemExit(__doc__)
