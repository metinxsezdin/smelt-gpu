#!/usr/bin/env python3
"""Build rawtri's 32x32 triangle inputs (tri.cmd + tri_va.bin) from fields, and label every word (OWNGEN-NOTES.md).

usage: mkown.py BASE OUT [--linear] [--keep22] [--check] [--labels] [--split NAME]
       mkown.py BASE --compare OUT CAPDIR      compare OUT's words with a vendor capture's tri.cmd/tri_va.bin
BASE    folder with the smallest working input (scratchpad gfxown/w3: tri.cmd, tri_va.bin). Only the ranges named
        COPIED below are read from it, at run time; the repository holds no vendor program words.
OUT     receives tri.cmd, tri_va.bin, labels.txt (one line per non-zero word: address, value, class, name).
--check  compare the output with BASE word for word (tri.cmd and every buffer) and print the counts per class.
--linear 32x32 linear RGBA8 target without the copy job (TARGET-NOTES 6.5): 3D +0xf8, target image state, two USC
         patches; the TDM command and the buffers only the copy or the FBC need (7, 21, 28, 29, 30) are zeroed
         (rawtri insists on 31 records; with --drop they are left out instead). Run only with --nocopy.
--drop   with --linear: leave the dropped buffers out of tri_va.bin (for smelt; rawtri refuses fewer than 31).
--keep22 with --linear: keep buffer 22 (0xf040010000, SPM image state; copy path by [guess] only).

Classes: O = ours (the field meaning is known, the value is computed here), K = constant (value known and emitted
here, meaning not known), C = copied (read from BASE at run time). Zero words are not counted.
Builders reused: vtx.build (VDM stream, PDS code/data of vertex, shared, fragment, render, bg, eot; term block),
vtx.dout (every other PDS word), mksize (file formats, size helpers). The command words follow smelt-cmd's build.rs
(the same fields, constants and labels: Measured/Fit/Guess/Partial/Input -> O, Unknown -> K).
"""
import os, struct, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import vtx, mksize  # noqa: E402
from mksize import f32, clog2, p2, rup  # noqa: E402

W = H = 32
GEN, PDS, USC = 0x8000000000, 0xda00000000, 0xe000000000
RED, CLEAR = 0xff0000ff, 0xff400000
CORNERS = [(-0.5, 0.5), (0.5, 0.5), (0.0, -0.5)]

# The 31 records rawtri maps (va, size, flags): the vendor's allocation list, kept as it is (rawtri wants 31).
BUFS = [(0xda00000000, 0x1000, 0x333), (0x8000000000, 0x3000, 0x333), (0xe000000000, 0x1000, 0x333),
        (0xf000000000, 0x1000, 0x333), (0x8000020000, 0x1000, 0x333), (0x8000021000, 0x1000, 0x333),
        (0xe000210000, 0x2a000, 0x333), (0x8000022000, 0x1000, 0x33), (0xda00010000, 0x9000, 0x333),
        (0x8000120000, 0x2000, 0x333), (0xfa00002000, 0x1000, 0x4000133), (0xe00023a000, 0x1000, 0x333),
        (0xda00019000, 0x1000, 0x333), (0xe00023b000, 0xb000, 0x333), (0xda0001a000, 0x4000, 0x333),
        (0xed00000000, 0x6000, 0x333), (0xe000246000, 0x4000, 0x333), (0xda0001e000, 0x1000, 0x333),
        (0x8000363000, 0x8000, 0x333), (0x800036b000, 0x4000, 0x333), (0xeb00001000, 0x1000, 0x333),
        (0xec00000000, 0x1000, 0x331), (0xf040010000, 0x1000, 0x333), (0xeb00002000, 0x20000, 0x333),
        (0xda0001f000, 0x20000, 0x333), (0x8000375000, 0x20000, 0x333), (0xe00024a000, 0x11000, 0x333),
        (0xf040011000, 0x20000, 0x333), (0xf040031000, 0x20000, 0x331), (0x8000395000, 0x20000, 0x331),
        (0xda0003f000, 0x1000, 0x331)]

# Layout (rawtri's 32x32 addresses = smelt-cmd Layout::vendor at 32x32).
IMAGE, CONSTS, TDM_STREAM, READBACK = 0x800036f000, 0x8000375000, 0x8000395000, 0x8000373000
SPM = 0x8000371000
STATE_RECORD, TERM_ONLY = 0x8000020d80, 0x8000020980
TA_CTRL, GEOM_A, GEOM_B = 0x8000122100, 0x800011f080, 0x800011f100
FRAG_CTX, GEOM_CTX_BASE, GEOM_CTX_PTR = 0x8000120000, 0xeb00000000, 0x80000ba080
TDM_SCRATCH = 0x8000022000

# Programs: where we place them (PDS heap offsets) and which USC entry each starts.
P_RENDER_DATA, P_BG_DESC, P_BG_CODE, P_BG_DATA = 0x1f070, 0x1d680, 0x1d700, 0x1f080
P_EOT_DESC, P_EOT_CODE, P_EOT_DATA = 0x1d780, 0x1d800, 0x1f090
P_SPM_DESC, P_PIX_DESC, P_FRAG_CODE, ED_INDEX = 0x1d980, 0x1db80, 0x1dc00, 0xd1
P_TDM_CODE, P_TDM_DATA, P_TDM_DESC = 0x3f000, 0x3f080, 0x3f100
U_BG, U_PRBG, U_SPM, U_VS, U_SH, U_PIX, U_FRAG, U_EOR = (0xe000249280, 0xe000249300, 0xe000249400, 0xe000249480,
                                                       0xe000249580, 0xe000249600, 0xe000249680, 0xe00024a000)
U_TDM = 0xe0000173a0      # the copy's USC program: in no buffer we map (GFXOWN-NOTES section 1)
CTX_PDS = 0xda00012e20    # 8 context store/resume PDS programs, 0x40 apart (data, code at +0x30)
CTX_SP = [0xda00012d00, 0xda00012d50, 0xda00012d90, 0xda00012de0]
CTX_USC = [0xe000216300, 0xe0002163e0, 0xe000216494, 0xe000216574, 0xe000216628, 0xe000216708, 0xe0002167bc,
           0xe00021689c]
CTX_BUF = [0x80000bc000, 0x80000d5000, 0x80000ee000, 0x8000107000]   # our zeroed GPU-only buffers

# COPIED: vendor programs/data read from BASE at run time (address, bytes, what).
COPIED = [
    (0xe000000000, 0x00c, 'USC heap page 0: program at +0 (2-word group + end)'),
    (0xe000000100, 0x03c, 'USC heap page 0: program at +0x100'),
    (0xe000000400, 0x004, 'USC heap page 0: lone end group at +0x400'),
    (0xe000000800, 0x0bc, 'USC heap page 0: program at +0x800 (context-store shaped)'),
    (0x8000020984, 0x004, 'term block of buffer 20: word 1 (TERMINATE0 of another size?)'),
    (0xe000216300, 0x650, 'context store/resume USC programs (8)'),
    (0xda00012d00, 0x120, 'context SP programs (4), PDS SP words not decoded'),
    (0xfa00002000, 0x1000, 'PM meta table (kernel/firmware data)'),
    (U_BG, 0x14, 'bg USC program'), (U_PRBG, 0x28, 'prbg USC program'),
    (U_SPM + 0x10, 0x30, 'USC 0xe000249400 tail'), (U_VS, 0xcc, 'vertex USC program'),
    (U_SH, 0x14, 'shared USC program'), (U_PIX, 0x14, 'per-pixel USC program'),
    (U_FRAG, 0x3c, 'per-draw fragment USC program (S fields: mkfpatch.py)'),
    (0xf040010000, 0x8, 'image state +0 (SPM page head)'),
    (U_EOR + 0x8, 4, 'eor USC word +8'), (U_EOR + 0x10, 0x18, 'eor USC tail'),
]


class Img:
    def __init__(s, base):
        s.base = base
        s.cmd = {k: ([0] * (n // 4), [None] * (n // 4)) for k, n in mksize.PARTS}
        s.buf = {va: [sz, fl, [0] * (sz // 4), [None] * (sz // 4)] for va, sz, fl in BUFS}

    def find(s, a):
        for va, b in s.buf.items():
            if va <= a < va + b[0]: return b, (a - va) // 4
        raise SystemExit('address %#x in no buffer' % a)

    def put(s, a, ws, cls, name):
        b, i = s.find(a)
        for k, w in enumerate(ws): b[2][i + k] = w & 0xffffffff; b[3][i + k] = (cls, name)

    def put64(s, a, v, cls, name): s.put(a, [v & 0xffffffff, v >> 32], cls, name)

    def c(s, part, off, v, cls, name):
        s.cmd[part][0][off // 4] = v & 0xffffffff; s.cmd[part][1][off // 4] = (cls, name)

    def c64(s, part, off, v, cls, name):
        s.c(part, off, v, cls, name); s.c(part, off + 4, v >> 32, cls, name)

    def copy(s, a, n, name):
        bw = None
        for va, sz, fl, w in s.base:
            if va <= a < va + sz: bw = w[(a - va) // 4:(a - va + n) // 4]
        if bw is None: raise SystemExit('BASE has no %#x' % a)
        s.put(a, bw, 'C', name)


def lo(a): return a & 0xffffffff


# ------------------------------------------------------------------ commands (smelt-cmd build.rs)
def commands(m, linear):
    m.c64('ctxF', 0x08, FRAG_CTX, 'O', 'fragment context store buffer')
    m.c64('ctxG', 0x08, GEOM_CTX_BASE, 'O', 'VDM context state base (0xeb00000000)')
    m.c64('ctxG', 0x10, GEOM_CTX_PTR, 'O', 'TA context state base')
    W1 = [(0x04980000, 0x049c0000), (0x04800000, 0x04840000)] * 2
    for r in range(4):
        o = 0x18 + 0x38 * r
        for t in range(2):
            p = CTX_PDS + 0x40 * (r + 4 * t); q = o + 0x18 * t
            m.c('ctxG', q, 1, 'K', 'context task word 0')
            m.c('ctxG', q + 4, W1[r][t], 'K', 'context task W1')
            m.c('ctxG', q + 8, (p + 0x30 - PDS) >> 4, 'O', 'context PDS code >> 4')
            m.c('ctxG', q + 0xc, 0x00800006, 'K', 'context task data-size word')
            m.c('ctxG', q + 0x10, p - PDS, 'O', 'context PDS data')
        m.c('ctxG', o + 0x30, 0x5848, 'K', 'context TASK2 word')
        m.c('ctxG', o + 0x34, CTX_SP[r] - PDS, 'O', 'context SP program')
    sz = (rup(W, 8) - 1) | (rup(H, 8) - 1) << 16 if not linear else (W - 1) | (H - 1) << 16
    m.c64('TA', 0x10, TA_CTRL, 'O', 'TA control page'); m.c('TA', 0x18, lo(STATE_RECORD), 'O', 'state record')
    m.c('TA', 0x1c, 0x20000 | STATE_RECORD >> 32, 'O', 'state record hi | UNKNOWN bits (partial)')
    for o, v in ((0x20, 0x3b9ed528), (0x38, 0xd8c00), (0x3c, 0x20), (0x40, 0x20), (0x44, 0x20), (0x68, 0x88),
                 (0x70, 1), (0x74, 0x202), (0x78, 1), (0x90, 3)):
        m.c('TA', o, v, 'K', 'UNKNOWN_TA_%03X' % o)
    m.c64('TA', 0x48, GEOM_A, 'O', 'geometry A'); m.c64('TA', 0x50, GEOM_B, 'O', 'geometry B')
    m.c('TA', 0x5c, 0x10000, 'O', 'has geometry [guess]'); m.c('TA', 0x84, sz, 'O', 'size (W8-1)|(H8-1)<<16')
    for o, v in ((0x38, 0x200), (0x44, 0x787000), (0x48, 0x787000), (0x4c, 0x47540), (0x50, 0x47540),
                 (0x1b8, 0xd8c00), (0x1bc, 0x20), (0x1c0, 0x20), (0x1c4, 0x20), (0x1d8, 0x08000001),
                 (0x1f0, 0x08000001), (0x210, 0x88), (0x238, 0x10)):
        m.c('3D', o, v, 'K', 'UNKNOWN_3D_%03X' % o)
    m.c('3D', 0x54, P_RENDER_DATA, 'O', 'per-render PDS data (eor descriptor)')
    m.c('3D', 0x68, sz, 'O', 'size'); m.c('3D', 0x6c, sz, 'O', 'size')
    w8, h8 = (W, H) if linear else (rup(W, 8), rup(H, 8))
    w16, h16 = (W, H) if linear else (rup(W, 16), rup(H, 16))
    inv = lambda at32, n: f32(struct.unpack('<f', struct.pack('<I', at32))[0] * 32.0 / n)
    m.c('3D', 0x74, inv(0x3c09309c, w8), 'O', 'tan15/W8'); m.c('3D', 0x78, inv(0x3c09309c, h8), 'O', 'tan15/H8')
    m.c('3D', 0x7c, inv(0x3d5db3d9, w8), 'O', 'sqrt3/W8'); m.c('3D', 0x80, inv(0x3d5db3d9, h8), 'O', 'sqrt3/H8')
    m.c('3D', 0x84, f32(mksize.K84 * w8), 'O', 'K*W8 [fit]'); m.c('3D', 0x88, f32(mksize.K84 * h8), 'O', 'K*H8 [fit]')
    for o, v in ((0x90, TA_CTRL), (0x98, GEOM_A), (0xa0, GEOM_B), (0xa8, GEOM_B)): m.c64('3D', o, v, 'O', 'address')
    q = 0x00182100 | (0 if linear else clog2(W) << 24 | clog2(H) << 29 | 1 << 22) | (0 if linear else 1 << 3) | 1 << 17
    m.c('3D', 0xf8, q, 'O', 'clog2 W/H, twiddled, RGBA8, FBC over UNKNOWN bits (partial)')
    m.c('3D', 0xfc, q >> 32, 'O', 'clog2 H bit 3')
    m.c('3D', 0x100, h16 - 1, 'O', 'H16-1'); m.c('3D', 0x104, w16 - 1, 'O', 'W16-1')
    m.c('3D', 0x10c, (W if linear else p2(W)) - 1, 'O', 'row: Wp-1 / W-1')
    for o, v, n in ((0x1c8, P_BG_DESC, 'bg USC-start PDS (descriptor+code)'), (0x1cc, P_BG_CODE, 'bg DMA PDS code'),
                    (0x1d0, P_BG_DATA, 'bg DMA PDS data'), (0x1e0, P_EOT_DESC, 'prbg USC-start PDS'),
                    (0x1e4, P_EOT_CODE, 'prbg DMA PDS code'), (0x1e8, P_EOT_DATA, 'prbg DMA PDS data')):
        m.c('3D', o, v, 'O', n)
    if linear: return          # no copy job: the TDM command stays zero (run with --nocopy)
    m.c64('TDM', 0x08, TDM_SCRATCH, 'O', 'TDM scratch page'); m.c64('TDM', 0x18, TDM_STREAM + 0x80, 'O', 'TDM stream+0x80')
    for o, v in ((0x10, 0x20), (0x14, 0x20), (0x20, 0x080c0001), (0x24, 0x10010), (0x28, 0x10000)):
        m.c('TDM', o, v, 'K', 'UNKNOWN_TDM_%03X' % o)


# ------------------------------------------------------------------ buffers
def pds_usc_start(m, desc, usc, hi, name):
    """Descriptor {exe >> 2, hi} at desc, and at desc + 0x20 the PDS code that starts it: dout.U data[0:1], data[2] end
    (= f4001002). The data segment is the descriptor itself (word 2 = 0)."""
    m.put(desc, [(usc - USC) >> 2], 'O', name + ': USC exe >> 2')
    if hi: m.put(desc + 4, [hi], 'K', name + ': descriptor high word (temps/bit 16 [unk])')
    m.put(desc + 0x20, [vtx.dout(2, 0, 4, end=1)], 'O', name + ': dout.U data[0:1], data[2] end')


def buffers(m, linear, keep22):
    # buffer 0: PDS heap page 0. Encodings known, role not [guess: fixed programs]; GFXOWN-NOTES / OWNGEN-NOTES 3.
    m.put(PDS + 0x20, [vtx.dout(2, 0, 4, end=1)], 'K', 'PDS page 0 +0x20: dout.U data[0:1] end (role unknown)')
    m.put(PDS + 0x80, [vtx.dout(2, 0, 4, end=1)], 'K', 'PDS page 0 +0x80: dout.U data[0:1] end (role unknown)')
    m.put(PDS + 0x100, [0xd2800000], 'K', 'PDS page 0 +0x100: halt? (role unknown)')
    # buffer 4: state record (TA +0x18) and the term block of buffer 20's terminate-only stream
    k = lo(CONSTS)
    m.put(STATE_RECORD, [(k + 0x1a0) >> 3], 'O', 'state record: (consts+0x1a0)>>3')
    m.put(STATE_RECORD + 4, [0x2010], 'K', 'UNKNOWN_SR_004')
    m.put(STATE_RECORD + 8, [k + 0x1b0, 0x10000 | CONSTS >> 32], 'O', 'state record: consts+0x1b0 (hi: partial)')
    m.put(TERM_ONLY, [0x02000000], 'O', 'term block header: pres_terminate [fit]')
    m.put(0xeb00001000, [(TERM_ONLY - GEN) >> 2], 'O', 'terminate-only stream: term >> 2')
    m.put(0xeb00001004, [0x0100c020], 'K', 'terminate-only stream word 1')
    # buffer 8: the 8 context PDS programs (dout.W, dout.W, dout.U end) and their data
    for i in range(8):
        d = CTX_PDS + 0x40 * i
        m.put64(d, CTX_BUF[i // 2], 'O', 'context buffer address')
        m.put(d + 8, [0x43, 0x8000040c, 0x4000], 'K', 'context PDS data: DOUTW ctrl / ctrl / value')
        m.put64(d + 0x18, (CTX_USC[i] - USC) >> 2, 'O', 'context USC exe >> 2')
        m.put(d + 0x30, [vtx.dout(1, 0, 4), vtx.dout(1, 2, 6), vtx.dout(2, 3, 16, end=1)], 'O',
              'context PDS code: dout.W q0->w2, dout.W q2->w3, dout.U q3, w8 end')
    # buffer 14: USC-start descriptors, bg/prbg DMA code, vertex/shared/fragment code (vtx.build)
    pds_usc_start(m, PDS + P_BG_DESC, U_BG, 0x10002, 'bg')
    pds_usc_start(m, PDS + P_EOT_DESC, U_PRBG, 0x10002, 'prbg')
    m.put(PDS + P_SPM_DESC, [(U_SPM - USC) >> 2], 'O', 'descriptor of USC 0xe000249400 (referenced by nothing)')
    pds_usc_start(m, PDS + P_PIX_DESC, U_PIX, 2, 'per-pixel')
    m.put(PDS + P_BG_CODE, [vtx.dout(0, 0, 4, end=1)], 'O', 'bg DMA code: dout.D data[0:1], data[2] end')
    m.put(PDS + P_EOT_CODE, [vtx.dout(0, 0, 4, end=1)], 'O', 'prbg DMA code: dout.D data[0:1], data[2] end')
    nl = 1; st = CONSTS + 0x100 + 0x10 * nl
    f = dict(w=W, h=H, tris=1, clear_only=False, render_usc=U_EOR, tiles=0, clear_word=CLEAR, eot_word=0x04001100,
             vs_usc=U_VS, vs_hi=2, fs_dmas=[(CONSTS + 0x20, 1, 4)], fs_usc=U_FRAG, fs_hi=2, vb=None,
             sh_dmas=[(CONSTS, 1, 7), (CONSTS + 0x100, 0xa, 4)], sh_usc=U_SH, state=st, term=st + 0x80)
    ob = vtx.build(f)
    for nm in ('code_vs', 'code_sh', 'code_fs'): m.put(ob[nm][0], ob[nm][1], 'O', 'vtx.build ' + nm)
    # pds data: every word is an operand vtx.build places; the USC high words (2) are constants
    a, ws = ob['pds_data']
    for i, w in enumerate(ws):
        m.put(a + 4 * i, [w], 'K' if w == 2 else 'O', 'vtx.build pds_data' + (' (USC hi word)' if w == 2 else ''))
    # buffer 15: PDS indirect entry 0xd1
    e = 0xed00000000 + 16 * ED_INDEX
    m.put(e, [P_PIX_DESC >> 4, P_FRAG_CODE >> 8], 'O', '0xed entry: per-pixel descriptor >> 4, fragment code >> 8')
    m.put(e + 8, [0x10000101], 'K', '0xed entry word 2 (SIZEINFO-like [guess])')
    # buffer 16 / 26: tile-count words of 0xe000249400 and the FBC-dependent eor words (measured tables)
    tw = list(mksize.USC_TILES[1])
    if linear: tw[3] = mksize.USC_LINEAR_C[(W, H)]
    m.put(U_SPM, tw, 'K', 'USC 0xe000249400 +0..+c: tile-count table (TARGET 6.2)')
    m.put(U_EOR, [0x2520019c, 0x80000478] if linear else [0x0000019c, 0x80000400], 'K', 'eor +0/+4 (FBC table)')
    m.put(U_EOR + 0xc, [0x80004480 if linear else 0x80004420], 'K', 'eor +c (FBC table)')
    # buffer 21: FBC table entry (compressed only)
    if not linear:
        m.put(0xec00000000, [(IMAGE >> 8 & 0xffffffff) | 1], 'O', 'FBC entry: image >> 8 | 1')
        m.put(0xec00000004, [0x8a000c00 | 1 << 18], 'O', 'FBC format word: RGBA8 bit 18 (partial)')
    # buffer 22: SPM texture state +0x20 (smelt spm_state)
    if keep22:
        q = 0x000c0b60 | 1 | (W - 1) << 27 | (H - 1) << 42
        m.put(0xf040010020, [lo(q), q >> 32], 'O', 'SPM state: size (partial)')
        m.put(0xf040010028, [lo(SPM), 0x40000000 | SPM >> 32], 'O', 'SPM buffer address (hi partial)')
        m.put(0xf040010030, [0x100], 'K', 'UNKNOWN_TEX_SPMA_010')
    # buffer 23: VDM stream (vtx.build), labels as smelt vdm()
    a, ws = ob['stream']; KV = {0x00, 0x04, 0x0c, 0x1c, 0x28, 0x2c, 0x38, 0x3c, 0x44, 0x4c, 0x50, 0x54, 0x5c, 0x68, 0x6c,
                                0x74, 0x7c, 0x84}
    for i, w in enumerate(ws): m.put(a + 4 * i, [w], 'K' if 4 * i in KV else 'O', 'VDM stream +%#x' % (4 * i))
    # buffer 25: constants (smelt consts()) + vtx.build draw record / term / state ptrs
    K_ = {0x10c: 6, 0x114: 0x20010000, 0x11c: 0x0e000000, 0x148: 0x29e12e13, 0x15c: 0x000106a0, 0x184: 0x10000000,
          0x1a0: 0x400, 0x1a4: 0x11, 0x1b8: 1, 0x1d0: 0x04001100}
    for o, v in K_.items(): m.put(CONSTS + o, [v], 'K', 'UNKNOWN_K_%03X' % o)
    # PPP state block words that smelt still calls UNKNOWN but GFXOWN-NOTES 3.1 gives a fitted/tested meaning
    m.put(CONSTS + 0x110, [0x00ff0d87], 'O', 'PPP STATE_HEADER: present items [fit]')
    m.put(CONSTS + 0x118, [7 << 17 | 1 << 21 | 0x0f << 8], 'O', 'ISPA dcmpmode 7, dwritedisable, pointlinewidth 15 [test r10]')
    m.put(CONSTS + 0x144, [f32(1.0)], 'O', 'viewport m2 = 1.0 [fit]')
    m.put(CONSTS + 0x14c, [4 << 24 | 1 << 16], 'O', 'OUTPUT_SEL vtxsize 4, rhw_pres [fit]')
    m.put(CONSTS + 0x124, [ED_INDEX], 'O', 'pds_state_ptr2 = index of our 0xed entry')
    for i, (x, y) in enumerate(CORNERS): m.put(CONSTS + 8 * i, [f32(x), f32(y)], 'O', 'push constant: corner')
    m.put(CONSTS + 0x18, [1], 'O', 'push constant: triangle count')
    m.put(CONSTS + 0x20, [f32((RED >> 8 * i & 0xff) / 255.0) for i in range(4)], 'O', 'colour RGBA float')
    m.put(CONSTS + 0x100, [0x55555556, f32(0.5), f32(1.0)], 'O', 'vertex literals (/3 magic, 0.5, 1.0) [guess]')
    m.put(ob['draw'][0], ob['draw'][1], 'O', 'vtx.build draw')
    m.put(ob['state_pds'][0], ob['state_pds'][1][:1], 'O', 'vtx.build state_pds: fragment PDS data')
    tx, ty = (W + 31) // 32, (H + 31) // 32
    m.put(CONSTS + 0x128, [0x80000000 | (tx - 1), ty - 1, f32(W / 2), f32(W / 2), f32(H / 2), f32(H / 2)], 'O',
          'region clip (tiles), viewport scale')
    a, ws = ob['term']
    for i, w in enumerate(ws):
        m.put(a + 4 * i, [w], {0: 'O', 4: 'K', 5: 'K', 10: 'K', 12: 'O', 16: 'K'}.get(i, 'O'), 'vtx.build term +%#x' % (4 * i))
    m.put(CONSTS + 0x194, [(ty - 1) | (tx - 1) << 18], 'O', 'TERMINATE0 clip right/bottom')
    # buffer 27: colour target image state (smelt target_state)
    q = 0x00060218 | 1 << 7 | (4 if linear else 1) | (W - 1) << 27 | (H - 1) << 42
    m.put(0xf040011000, [lo(q), q >> 32], 'O', 'target state: layout, format, size (partial)')
    if linear:
        m.put(0xf040011008, [lo(IMAGE), 0x40000000 | IMAGE >> 32 | (W - 1) << 14], 'O', 'target address, stride (partial)')
    else:
        m.put(0xf04001100c, [0x40002000], 'O', 'FBC bit | UNKNOWN (partial)'); m.put(0xf04001101c, [0x20000], 'O', 'FBC on')
    m.put(0xf040011020, [0xfff, 0x01024000], 'K', 'target state +0x20/+0x24 (not in smelt target_state)')
    if linear: return
    # copy job: 28 copy source state, 29 TDM stream, 30 copy PDS
    q = 0x000c0b60 | 1 | (W - 1) << 27 | (H - 1) << 42
    m.put(0xf040031000, [lo(q), q >> 32], 'O', 'copy source: size (partial)')
    m.put(0xf04003100c, [0x40002000], 'O', 'FBC (partial)'); m.put(0xf04003101c, [0x20000], 'O', 'FBC on')
    m.put(0xf040031010, [0x100], 'K', 'UNKNOWN_TEX_COPY_010'); m.put(0xf040031020, [0xfff, 0x24000], 'K', 'UNKNOWN_TEX_COPY_02x')
    t = TDM_STREAM
    for o, v in ((0, 0x04003100), (0x80, 0x20000005), (0x84, 0x002da100), (0xa4, 2), (0xa8, 0x54000000),
                 (0xc4, 0x08000001), (0xc8, 8)):
        m.put(t + o, [v], 'K', 'UNKNOWN_TDMS_%03X' % o)
    for o, v in ((0x8c, H - 1), (0x90, W - 1), (0x98, W - 1), (0x9c, lo(READBACK)), (0xa0, 0x168000 | READBACK >> 32),
                 (0xac, W - 1), (0xb0, H - 1), (0xb4, P_TDM_CODE), (0xb8, P_TDM_DESC), (0xc0, P_TDM_DATA)):
        m.put(t + o, [v], 'O', 'TDM stream field')
    m.put(PDS + P_TDM_CODE, [vtx.dout(0, 0, 4, end=1)], 'O', 'copy DMA code')
    m.put64(PDS + P_TDM_DATA, TDM_STREAM, 'O', 'copy DMA source'); m.put(PDS + P_TDM_DATA + 8, [vtx.ctrl(0, 1)], 'O', 'ctrl')
    m.put(PDS + P_TDM_DESC, [(U_TDM - USC) >> 2, 2], 'K', 'copy USC descriptor (program not in any buffer)')
    m.put(PDS + P_TDM_DESC + 0x20, [vtx.dout(2, 0, 4, end=1)], 'O', 'copy USC-start code')


LIN_DROP = [0x8000022000, 0xec00000000, 0xf040031000, 0x8000395000, 0xda0003f000]


def generate(base_dir, linear=False, keep22=False):
    base = mksize.read_va(os.path.join(base_dir, 'tri_va.bin'))
    m = Img(base)
    commands(m, linear)
    # TA +0xa0: firmware address of the TA sync prim; rawtri writes it at run time (sync_fw + 0x10)
    bc = mksize.read_cmd(os.path.join(base_dir, 'tri.cmd'))
    m.c('TA', 0xa0, bc['TA'][0xa0 // 4], 'C', 'TA sync prim FW address (replaced by rawtri at run time)')
    for a, n, name in COPIED:
        if keep22 or not (linear and a == 0xf040010000): m.copy(a, n, name)
    buffers(m, linear, keep22 or not linear)
    return m


def write(m, out, drop=()):
    os.makedirs(out, exist_ok=True)
    mksize.write_cmd(os.path.join(out, 'tri.cmd'), {k: m.cmd[k][0] for k, _ in mksize.PARTS})
    B = [[va, b[0], b[1], b[2]] for va, b in m.buf.items() if va not in drop]
    mksize.write_va(os.path.join(out, 'tri_va.bin'), B)
    with open(os.path.join(out, 'labels.txt'), 'w') as f:
        for k, _ in mksize.PARTS:
            for i, (w, l) in enumerate(zip(*m.cmd[k])):
                if w: f.write('%s+%03x %08x %s %s\n' % (k, 4 * i, w, l[0] if l else '?', l[1] if l else 'UNLABELLED'))
        for va, b in m.buf.items():
            for i, (w, l) in enumerate(zip(b[2], b[3])):
                if w: f.write('%x %08x %s %s\n' % (va + 4 * i, w, l[0] if l else '?', l[1] if l else 'UNLABELLED'))
    import ptrcheck  # every builder's output: PDS/USC pointers must land on blocks of the right kind
    ptrcheck.check_dir(out)


def counts(m):
    rows = []
    for k, _ in mksize.PARTS:
        c = {'O': 0, 'K': 0, 'C': 0, '?': 0}
        for w, l in zip(*m.cmd[k]):
            if w: c[l[0] if l else '?'] += 1
        rows.append(('tri.cmd ' + k, c))
    for va, b in m.buf.items():
        c = {'O': 0, 'K': 0, 'C': 0, '?': 0}
        for w, l in zip(b[2], b[3]):
            if w: c[l[0] if l else '?'] += 1
        rows.append(('%x' % va, c))
    return rows


def print_counts(m):
    tot = {'O': 0, 'K': 0, 'C': 0, '?': 0}
    print('%-16s %5s %5s %5s %5s' % ('part', 'ours', 'const', 'copy', 'unlab'))
    for n, c in counts(m):
        if sum(c.values()):
            print('%-16s %5d %5d %5d %5d' % (n, c['O'], c['K'], c['C'], c['?']))
        for x in tot: tot[x] += c[x]
    print('%-16s %5d %5d %5d %5d   (non-zero words %d)' % ('TOTAL', tot['O'], tot['K'], tot['C'], tot['?'], sum(tot.values())))
    return tot


def check(m, ref_dir, only=None):
    """Word-for-word comparison with ref_dir's tri.cmd/tri_va.bin. only: set of buffer VAs (None = all)."""
    rc = mksize.read_cmd(os.path.join(ref_dir, 'tri.cmd')); rb = {b[0]: b for b in mksize.read_va(os.path.join(ref_dir, 'tri_va.bin'))}
    bad = []; n = 0
    for k, _ in mksize.PARTS:
        for i, (a, b) in enumerate(zip(m.cmd[k][0], rc[k])):
            n += 1
            if a != b: bad.append('%s+%03x ours %08x ref %08x' % (k, 4 * i, a, b))
    for va, b in m.buf.items():
        if only is not None and va not in only: continue
        if va not in rb: bad.append('%x: not in reference' % va); continue
        r = rb[va][3]
        if rb[va][1] != b[0] or rb[va][2] != b[1]: bad.append('%x: size/flags differ' % va)
        for i, (x, y) in enumerate(zip(b[2], r)):
            n += 1
            if x != y: bad.append('%x ours %08x ref %08x %s' % (va + 4 * i, x, y, (b[3][i] or ('?', ''))[1]))
    return n, bad


def main(a):
    if len(a) < 2: print(__doc__); return 2
    base, out = a[0], a[1]
    if out == '--compare':
        # mkown.py BASE --compare OUT CAPDIR: words of OUT that are non-zero, compared with a capture
        gen, cap = a[2], a[3]
        gc = mksize.read_cmd(os.path.join(gen, 'tri.cmd')); cc = mksize.read_cmd(os.path.join(cap, 'tri.cmd'))
        diff = [(k, 4 * i, x, y) for k, _ in mksize.PARTS for i, (x, y) in enumerate(zip(gc[k], cc[k])) if x != y]
        print('tri.cmd: %d words differ' % len(diff)); [print('  %s+%03x gen %08x cap %08x' % d) for d in diff]
        gb = {b[0]: b[3] for b in mksize.read_va(os.path.join(gen, 'tri_va.bin'))}
        cb = {b[0]: b[3] for b in mksize.read_va(os.path.join(cap, 'tri_va.bin'))}
        for va, w in gb.items():
            if va not in cb: print('%x: not in the capture (%d non-zero words here)' % (va, sum(1 for x in w if x))); continue
            nz = [i for i, x in enumerate(w) if x]; d = [i for i in nz if w[i] != cb[va][i]]
            print('%x: %d non-zero here, %d equal to the capture%s' % (va, len(nz), len(nz) - len(d),
                  ''.join('\n    +%05x gen %08x cap %08x' % (4 * i, w[i], cb[va][i]) for i in d[:12])))
        for va in cb:
            if va not in gb: print('%x: only in the capture (%d non-zero words)' % (va, sum(1 for x in cb[va] if x)))
        return 0
    linear = '--linear' in a; keep22 = '--keep22' in a
    m = generate(base, linear, keep22)
    if linear:
        for va in LIN_DROP + ([] if keep22 else [0xf040010000]):
            b = m.buf[va]; b[2][:] = [0] * len(b[2]); b[3][:] = [None] * len(b[3])
    write(m, out, (LIN_DROP + ([] if keep22 else [0xf040010000])) if (linear and '--drop' in a) else ())
    tot = print_counts(m)
    if '--check' in a:
        n, bad = check(m, base)
        print('check against %s: %d words compared, %d differ' % (base, n, len(bad)))
        for x in bad[:40]: print('  ' + x)
        return 1 if bad or tot['?'] else 0
    return 1 if tot['?'] else 0


if __name__ == '__main__':
    sys.exit(main(sys.argv[1:]))
