#!/usr/bin/env python3
"""Batch valu4 (prepared, NOT run; vendor captures, own GLSL only): vertex float groups the census stroke/rect
shaders need beyond the mat4 row (top shapes 6,202 + 6,176 binds): min/max, divide, float compare + select, abs.
Operands are uniforms (captri6 vb=1 vm=1 ubo=1: u.a = SO = 0.5 0.25 0.125 0.375 at byte 64 of binding 3), results
go to the varying v, so every picture is a constant colour. 3 fit + 1 blind. captri = captri6 from iw20 (593a1f7f).
usage: genvalu4.py CAPDIR --push-from SP/iw20/push [--list]
Extended 2026-12-18 (never run before): the 4 runs above are uniform-only, which TARGET4-NOTES 8.2 says the vendor
moves out of the vertex program, so 14 runs were added with one per-vertex operand p.z = pos.z (R2, 0.5 in every
vertex, vcomp=4), one variable per run, each field >= 3 values: op (min, max, div), shared index of min (y, z, w),
compare predicate under a select (lt, eq, gt), consumer of a temporary (add, min, mul), output component of min
(x, y, z, w). Predictions are frozen in pred.txt + pred.sha256.
"""
import os, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import gencap8 as g8
from gencap8 import RUNS, FMOVE, unorm8, word, Fraction as F
RUNS.clear(); g8.MAXRUNS = 18; g8.BLINDMIN = 1
HEAD = ('#version 450\nlayout(location = 0) in vec4 pos;\n'
        'layout(set = 0, binding = 3) uniform U { layout(offset = 64) vec4 a; } u;\nlayout(location = 0) out vec4 v;\n')


def run(n, exprs, vals, q, blind=False):
    vert = HEAD + 'void main() {\n  v = vec4(%s);\n  gl_Position = pos;\n}\n' % ', '.join(exprs)
    RUNS[n] = dict(fam='VALU', blind=blind, args='vb=1 vcomp=4 vm=1 ubo=1', q=q, exp=word([unorm8(F(x)) for x in vals]),
                   tol=1, vert=vert, frag=FMOVE, comps=[], vals=[float(x) for x in vals])


run('v_minmax', ['min(u.a.x, u.a.y)', 'max(u.a.z, u.a.w)', '0.25', '0.25'], [F(1, 4), F(3, 8), F(1, 4), F(1, 4)], 'fmin, fmax of uniforms')
run('v_div', ['u.a.z / u.a.x', '0.25', '0.25', '0.25'], [F(1, 4), F(1, 4), F(1, 4), F(1, 4)], 'fdiv of uniforms (exact 0.25)')
run('v_cmpsel', ['u.a.x < u.a.y ? u.a.z : u.a.w', '0.25', '0.25', '0.25'], [F(3, 8), F(1, 4), F(1, 4), F(1, 4)], 'float compare + select')
run('xv_abs', ['abs(u.a.z - u.a.x)', 'min(u.a.y, u.a.w)', '0.25', '0.25'], [F(3, 8), F(1, 4), F(1, 4), F(1, 4)], 'abs of a difference, min', blind=True)

Q = '0.25'
def vr(n, k, expr, val, q):  # expr written to v component k, 0.25 elsewhere
    e = [Q] * 4; e[k] = expr; vals = [F(1, 4)] * 4; vals[k] = val
    run(n, e, vals, q)


# op (R2 = p.z with S = u.a.y), to v.x
vr('w_min', 0, 'min(pos.z, u.a.y)', F(1, 4), 'op sweep: fmin R*S')
vr('w_max', 0, 'max(pos.z, u.a.y)', F(1, 2), 'op sweep: fmax R*S')
vr('w_div', 0, 'pos.z / u.a.x', F(1), 'op sweep: fdiv R/S (exact 1.0)')
# shared index of min (u.a.y is w_min)
vr('w_minz', 0, 'min(pos.z, u.a.z)', F(1, 8), 'shared index sweep: fmin R, S(a.z)')
vr('w_minw', 0, 'min(pos.z, u.a.w)', F(3, 8), 'shared index sweep: fmin R, S(a.w)')
# compare predicate, select between two uniforms (a.x = p.z = 0.5)
vr('w_clt', 0, 'pos.z < u.a.x ? u.a.y : u.a.z', F(1, 8), 'predicate sweep: R < S, select S')
vr('w_ceq', 0, 'pos.z == u.a.x ? u.a.y : u.a.z', F(1, 4), 'predicate sweep: R == S, select S')
vr('w_cgt', 0, 'pos.z > u.a.x ? u.a.y : u.a.z', F(1, 8), 'predicate sweep: R > S, select S')
# consumer of the temporary t = p.z * u.a.y = 0.125
vr('w_tadd', 0, 'pos.z * u.a.y + u.a.z', F(1, 4), 'temporary consumer sweep: (R*S) + S')
vr('w_tmin', 0, 'min(pos.z * u.a.y, u.a.w)', F(1, 8), 'temporary consumer sweep: min(R*S, S)')
vr('w_tmul', 0, 'pos.z * u.a.y * u.a.x', F(1, 16), 'temporary consumer sweep: (R*S) * S')
# output component of min (x is w_min)
vr('w_miny', 1, 'min(pos.z, u.a.y)', F(1, 4), 'output component sweep: fmin to v.y')
vr('w_minzc', 2, 'min(pos.z, u.a.y)', F(1, 4), 'output component sweep: fmin to v.z')
vr('w_minwc', 3, 'min(pos.z, u.a.y)', F(1, 4), 'output component sweep: fmin to v.w')

g8.PRED = """valu4 predictions (written before any run)
A1 v_minmax: one float group per op (the fragment min form 13,17,44,53 / max = min + 48, ISA-FRAG 3.3) with the
   uniform shared registers in A/B; varying outputs follow.
A2 v_div: a reciprocal group then a multiply (no single divide group).
A3 v_cmpsel: a float compare + select pair (INTR-NOTES: cond bits 44/48/49, bit 45; select A=false, C=true).
Blind xv_abs: a subtract group with an abs bit, then a min group as A1.
All pictures PASS with the expected colour.
Doubt (added 2026-12-18, before any run): TARGET4 8.2 says uniform-only arithmetic leaves the vertex program, so
A1-A3 and the blind run may show only a shared-register move (then they measure the per-draw program, not vertex ALU).
w_* runs (one per-vertex operand R2 = pos.z = 0.5, vcomp=4):
B1 op sweep w_min/w_max/w_div: min and max are one float group each in the vertex program with R2 and the S register
   in A/B (the fragment min/max form, max = min + 48); div is a reciprocal group then a multiply.
B2 shared index sweep w_min/w_minz/w_minw: only the shared-register field changes, by one per component (S(k+1), S(k+2)).
B3 predicate sweep w_clt/w_ceq/w_cgt: a compare + select pair; only the condition bits change between the three.
B4 temporary sweep w_tadd/w_tmin/w_tmul: the R*S product forwarded to the consumer (TARGET4 8.1 bits 8/18 + 34-36),
   or an fma for w_tadd.
B5 output component sweep w_min/w_miny/w_minzc/w_minwc: only the output register of the min changes, by one.
"""
if __name__ == '__main__':
    sys.argv[0] = 'genvalu4'
    rc = g8.main()
    if rc == 0 and '--list' not in sys.argv:
        import hashlib
        cap = os.path.abspath(sys.argv[1]); h = hashlib.sha256(open(cap + '/pred.txt', 'rb').read()).hexdigest()
        open(cap + '/pred.sha256', 'w').write(h + '  pred.txt\n'); print('pred.txt sha256', h)
    sys.exit(rc)
