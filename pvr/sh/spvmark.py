"""Puts the mark NoContraction where GLSL cannot: on the conversions of a SPIR-V module, as iOS's modules have it (gencapblur3.py, gencapmark.py)."""
import struct
DECORATE, NO_CONTRACTION, CONVERT, SUMS = 71, 42, 115, (127, 129, 131, 133, 136, 142)              # OpFNegate, FAdd, FSub, FMul, FDiv, VectorTimesScalar


def mark(b, how):
    """-> (the module with NoContraction on these operations and on no other, how many). how: c every conversion between floats, h those to half alone, a every conversion, sum and product, 0 none"""
    w = list(struct.unpack('<%dI' % (len(b) // 4), b)); i = 5; I = []
    while i < len(w): n = w[i] >> 16; I.append(w[i:i + n]); i += n
    op = lambda x: x[0] & 0xffff; half = {x[1] for x in I if op(x) == 22 and x[2] == 16}; half |= {x[1] for x in I if op(x) == 23 and x[2] in half}
    ids = [x[2] for x in I if op(x) == CONVERT and (how in 'ca' or how == 'h' and x[1] in half) or how == 'a' and op(x) in SUMS]
    I = [x for x in I if not (op(x) == DECORATE and x[2] == NO_CONTRACTION)]
    # decorations stand behind the names and in front of the first type
    at = next(k for k, x in enumerate(I) if 19 <= op(x) <= 39 or op(x) in (41, 42, 43, 44)); I[at:at] = [[3 << 16 | DECORATE, n, NO_CONTRACTION] for n in ids]
    return struct.pack('<%dI' % (5 + sum(map(len, I))), *w[:5], *(y for x in I for y in x)), len(ids)
