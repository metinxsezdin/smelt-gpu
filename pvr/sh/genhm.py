#!/usr/bin/env python3
"""Batch hm (one vendor capture, own GLSL only): reference for the own pair vp_hm + p_hm (compiler tests, the
5ad492e8d7 shape): gl_Position = u.m * pos from a uniform buffer, uv = q * u2.so.xy + u2.so.zw written but read by
no fragment (does the vendor drop it too: 8 or 10 vertex outputs?), half4 colour moved to a noperspective varying,
fragment o = col. Linear 32x32 RGBA8, the target of the first own run. captri6 values as genvs54 (vm=1, HC colour).
usage: genhm.py CAPDIR [--push-from DIR] [--list]
"""
import os, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import genvs54 as v
import gencap8 as g8
v.RUNS.clear(); g8.BLINDMIN = 0
v.S('hm_ref', 'own-pair reference: matrix UBO + unread uv (second UBO) + half4 colour, o = col, linear RGBA8',
    colour=True, fbody='o = col;', vals=v.HC)
v.RUNS['hm_ref']['args'] += ' tiling=linear'
g8.PRED = """hm prediction (written before the run)
H1 the vendor drops the unread uv: 8 vertex outputs (VDM header 0840005c), one uniform DMA (the matrix), no fma groups.
"""

if __name__ == '__main__':
    sys.argv[0] = 'genhm'
    sys.exit(g8.main())
