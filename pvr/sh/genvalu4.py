#!/usr/bin/env python3
"""Batch valu4 (prepared, NOT run; vendor captures, own GLSL only): vertex float groups the census stroke/rect
shaders need beyond the mat4 row (top shapes 6,202 + 6,176 binds): min/max, divide, float compare + select, abs.
Operands are uniforms (captri6 vb=1 vm=1 ubo=1: u.a = SO = 0.5 0.25 0.125 0.375 at byte 64 of binding 3), results
go to the varying v, so every picture is a constant colour. 3 fit + 1 blind. captri = captri6 from iw20 (593a1f7f).
usage: genvalu4.py CAPDIR --push-from SP/iw20/push [--list]
"""
import os, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import gencap8 as g8
from gencap8 import RUNS, FMOVE, unorm8, word, Fraction as F
RUNS.clear(); g8.MAXRUNS = 4; g8.BLINDMIN = 1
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

g8.PRED = """valu4 predictions (written before any run)
A1 v_minmax: one float group per op (the fragment min form 13,17,44,53 / max = min + 48, ISA-FRAG 3.3) with the
   uniform shared registers in A/B; varying outputs follow.
A2 v_div: a reciprocal group then a multiply (no single divide group).
A3 v_cmpsel: a float compare + select pair (INTR-NOTES: cond bits 44/48/49, bit 45; select A=false, C=true).
Blind xv_abs: a subtract group with an abs bit, then a min group as A1.
All pictures PASS with the expected colour.
"""
if __name__ == '__main__':
    sys.argv[0] = 'genvalu4'
    sys.exit(g8.main())
