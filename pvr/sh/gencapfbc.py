#!/usr/bin/env python3
"""Capture batch capfbc (prepared 2026-12-18, NOT run): the vendor's staging -> FBC copy of an optimal texture.
d44ec11 (pvr/TEXTURE-NOTES.md, DRAWS-NOTES.md): optimal textures are stored FBC-compressed (header byte per 8x8 block below
VA+0x100, ~0x2c-byte blocks); plain texels exist only in the staging page, so the vendor compresses with a GPU copy
(vkCmdCopyBufferToImage -> transfer/TDM job). This batch records that copy so our driver can submit the same.
push/captri = pvr/captri19.c (texhv=1 pattern=idx textiling=optimal; new texstorage/texmutable/texnocomp options).
  l_*  log mode (fulllog_gfx: every submitted command incl. the transfer job) and v_* va mode (vadump_gfx: staging page,
       FBC header+body pages) for BGRA8 8x8/16x16/32x32 and RGBA16F 16x16, pattern=idx (texel (x,y) = R x, G y,
       B (y*texw+x)&255, A ff), so source/destination addresses, sizes and format in the transfer words have >=3 values.
  u_*  uncompressed-optimal candidates on BGRA8 16x16: STORAGE usage, MUTABLE_FORMAT, VK_EXT_image_compression_control
       DISABLED (SKIP before vkCreateDevice if not exposed). Question: do the texel pages then hold plain (twiddled) idx
       words instead of FBC headers below VA+0x100?
  c_*  (added on request, a463cb1) 10-bit c0 clear words, A2R10G10B10 / A2B10G10R10, clear only plus one draw (fcol 0.25,0.75,0.3,0.3), va:
       4 fclr quads per format, each channel >=3 values incl. 0.6 (toward zero vs nearest), >1 / <0 (clamp), alpha
       0.33/0.5/0.67/1. Prediction gives only the nearest+clamp reference word; the vendor's rounding is the open question.
usage: gencapfbc.py OUT   (OUT must not exist; compiles SPIR-V with the NDK glslc and captri with NDK clang)
"""
import os, sys
HERE = os.path.dirname(os.path.abspath(__file__)); sys.path.insert(0, HERE)
import gencap10 as G
import gencapst as S
import gencapmix as M
import gencapfmt as F

RN = 16  # target size; pixel (8,8) samples texel floor(8.5*tn/16)


def idx(x, y, tw): return S.wd([x & 255, y & 255, (y * tw + x) & 255, 255])


J = []  # (name, mode, args, frag, prediction)
for fmt, tn in (('bgra8', 8), ('bgra8', 16), ('bgra8', 32), ('rgba16f', 16)):
    x = int((RN // 2 + 0.5) * tn / RN); tol = ' tol=1' if fmt == 'rgba16f' else ''
    a = 'tex=1 texfmt=%s texw=%d texh=%d texhv=1 pattern=idx check=tex size=%d pos=2%s' % (fmt, tn, tn, RN, tol)
    for m in ('log', 'va'):
        J.append(('%s_%s_%d' % (m[0], fmt, tn), m, a, S.TEXF(RN, RN),
                  'RESULT PASS; (%d,%d)=0x%08x%s; one transfer job staging(%d B) -> optimal %dx%d %s image' %
                  (RN // 2, RN // 2, idx(x, x, tn), ' (+-1)' if tol else '', tn * tn * (8 if fmt == 'rgba16f' else 4), tn, tn, fmt)))
for v, opt in (('storage', 'texstorage=1'), ('mutable', 'texmutable=1'), ('nocomp', 'texnocomp=1')):
    a = 'tex=1 texfmt=bgra8 texw=16 texh=16 texhv=1 pattern=idx check=tex size=%d pos=2 %s' % (RN, opt)
    p = 'RESULT PASS%s; (8,8)=0x%08x; open: texel page plain idx words or FBC headers' % (' or SKIP (extension/feature not exposed)' if v == 'nocomp' else '', idx(8, 8, 16))
    J.append(('v_u_%s' % v, 'va', a, S.TEXF(RN, RN), p))
    if v != 'mutable': J.append(('l_u_%s' % v, 'log', a, S.TEXF(RN, RN), p))

def ref(f, c):
    try: return F.pack(f, [min(max(v, 0.0), 1.0) for v in c])
    except (Exception, SystemExit): return None  # a channel on a rounding midpoint: no reference, expclr=0 (sure mismatch)


CQ = ((0.6, 0.3, 0.1, 0.33), (1.5, -0.5, 0.9, 0.5), (0.25, 0.75, 0.6, 0.67), (-0.1, 2.0, 0.4, 1.0))
D1 = (0.25, 0.75, 0.3, 0.3)  # capmix2's draw colour, packed value already confirmed there
for f in ('a2r10', 'a2b10'):
    for i, c in enumerate(CQ):
        r = ref(f, c)
        J.append(('c_%s_%d' % (f, i), 'va', 'fmt0=%s fmtchk=1 size=16 tol=1 pos=1 fclr=%s fcol=%s expect=0x%08x expclr=0x%08x' % (f, F.q(c), F.q(D1), F.pack(f, D1), r or 0), F.FV,
                  'draw 0x%08x; clear vs %s: PASS if the vendor rounds nearest+clamps, else FAIL with ? pixels (does not stop); '
                  'clear word read from the va dump (or RESULT SKIP)' % (F.pack(f, D1), 'nearest+clamp 0x%08x' % r if r else 'expclr=0 (midpoint, no reference, FAIL expected)')))

def main():
    if len(sys.argv) != 2: print(__doc__); return 1
    out = os.path.abspath(sys.argv[1])
    if os.path.exists(out): print('refused: %s exists' % out); return 1
    bad = 0
    for n, m, args, fr, p in J:
        d = os.path.join(out, 'push', 'tex', n); os.makedirs(d)
        for fn, src, st in (('tri.vert', G.TRI_VERT, 'vert'), ('tri.frag', fr, 'frag')):
            open(os.path.join(d, fn), 'w').write(src); bad += M.glslc(os.path.join(d, fn), st)
    bad += M.tool('captri19.c', os.path.join(out, 'push', 'captri'))
    h = M.finish(out, ['%s %s %s dir=tex/%s' % (n, m, a, n) for n, m, a, fr, p in J], ['%s %s' % (n, p) for n, m, a, fr, p in J], 'capfbc graphics (gencapfbc.py)')
    print('%d runs, %d failures, pred sha256 %s' % (len(J), bad, h)); return 1 if bad else 0


if __name__ == '__main__':
    sys.exit(main())
