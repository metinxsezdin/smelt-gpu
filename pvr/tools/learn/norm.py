"""One fixed-width form for every USC ALU group, so that 1-, 2- and 3-word groups can be solved together.

Observation (2026-12-22, offline): a group never ends in a word equal to its class default below, in any capture on
disk (`learn.py defaults` counts it). So the group length is not a field: the vendor drops trailing words that equal
the default. norm() puts the dropped words back and clears the end bits (31, 63, 95); denorm() does the reverse, so a
prediction of the 96 bits is also a prediction of the length.
Bit n = bit n%32 of word n/32, as in the notes. No vendor program is stored here, only the default words."""
END = 0x80000000
W = 0x7fffffff
# class -> default of word 1, word 2 (None: that word is never dropped)
DEFAULT = {'float': (0x00400808, 0x00000400),   # add mul fma min max compare select move floor sat ...
           'int': (None, 0x040c0a98),           # low byte 0x40/0x00 integer add family (8-byte add = 12-byte add)
           'cvt': (None, 0), 'sfu': (0, 0), 'other': (0, 0)}   # no default known: padded with 0, the length stays a fact
KNOWN = ('float', 'int')                                      # classes whose default was measured
NBITS = 96
ENDBITS = (31, 63, 95)


def cls(g):
    """encoding class from the low bits of word 0"""
    w = g[0]
    if w & 0x7f == 0x4a: return 'cvt'                  # int <-> float conversions, unpack
    if w & 0xf == 0xa: return 'sfu'                    # 0x1a sqrt / rsqrt family, 0x5a reciprocal
    if w & 0xf in (0xc, 0xe): return 'other'           # control 0x1c, memory 0x4e
    if w & 1 and w & 8 or w & 7 in (5, 7, 1, 3): return 'float'
    return 'int' if w >> 28 & 1 else 'other'


def norm(g, c=None):
    """words -> 96-bit int, or None when the class has no known default for a missing word"""
    c = c or cls(g); d = DEFAULT.get(c, (None, None)); w = [x & W for x in g]
    if len(w) > 3: return None
    while len(w) < 3:
        x = d[len(w) - 1]
        if x is None: return None
        w.append(x)
    return sum(x << 32 * i for i, x in enumerate(w))


def denorm(v, c='float'):
    """96-bit int -> words with the end bit, trailing default words dropped"""
    w = [(v >> 32 * i) & W for i in range(3)]; d = DEFAULT.get(c, (None, None))
    while len(w) > 1 and d[len(w) - 2] is not None and w[-1] == d[len(w) - 2]: w.pop()
    w[-1] |= END
    return tuple(w)


def explicit_default(g):
    """True if the group carries a trailing word that the default rule says must have been dropped"""
    d = DEFAULT[cls(g)]
    return cls(g) in KNOWN and 1 < len(g) < 4 and d[len(g) - 2] is not None and g[-1] & W == d[len(g) - 2]
