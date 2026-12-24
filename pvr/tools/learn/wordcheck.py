"""Every word a job of ours writes that depends on the fragment program, against captures of our own shaders (2026-12-24).

  wordcheck.py WORDS [ID=FILE...] CAPTURES...
    WORDS      what platform's test every_program_of_ours_is_placed_for_its_live_pipeline writes with SMELT_OWN_WORDS
    CAPTURES   folders whose out/ has *.va.ta3d

    ID=FILE    the program of pipeline ID is no compiler's: a captured one with groups changed, and FILE has that one's words. Only the words around ours are then held against its captures;
               the program itself is for groupcheck.py, and a line says so

For each program of ours: a capture with that very program (every word up to its end), and there
  start       12 words; the first is the program's address
  iterators   whole, but for the offsets of the varyings, which are the vertex program's
  entry       word 2; words 0, 1, 3 are addresses. Its bits 27 up are the words of PDS data, which follow from the number of DMAs: ours has one or two, the captures of a shader with more
              resources have more. So they are held against captures with ours' number of DMAs
  code        the DMA code, against captures with that number of DMAs
  DMAs        first register and length of each: the length must be one that captures have
  state       items 0, 1, 17, 18, 21 and bit 31 of item 8 come from the live pipeline; a difference to the capture's is shown, with what else it can come from
A word without a capture is said to be so."""
import concurrent.futures, inspect, sys, os, glob, struct, collections, re
sys.path[:0] = [os.path.dirname(os.path.abspath(__file__)), os.path.join(os.path.dirname(os.path.abspath(__file__)), '..')]
import frag_fields as FF

LEN = {0: 1, 1: 1, 2: 1, 3: 1, 4: 1, 5: 1, 6: 1, 7: 1, 8: 1, 9: 1, 10: 2, 11: 6, 16: 1, 17: 1, 18: 1, 19: 1, 20: 1, 21: 1, 22: 1, 23: 2}
END = 0x8000031c


def state(B):
    """the items of the first draw's state block"""
    w = None; n = 0x4000
    while n and not w: w = FF.words(B, 0xeb00002000, n); n //= 2
    for i in range(len(w or []) - 1):
        if w[i + 1] & 0xff000fff != 0x01000020 or not w[i]: continue
        n = (w[i + 1] >> 12 & 0xfff) // 4; b = FF.words(B, 0x8000000000 + (w[i] << 2), n); it = {}; k = 1
        if not b: continue
        for bit in range(32):
            if b[0] >> bit & 1:
                if bit not in LEN: k = -99; break
                it[bit] = b[k:k + LEN[bit]]; k += LEN[bit]
        if k == n and 8 in it: return it
    return None


def capture(f):
    B = FF.load_dump(f); it = state(B)
    if not it: return None
    e = FF.words(B, 0xed00000000 + 16 * (it[8][0] & 0xfff), 4)
    if not e: return None
    st = FF.words(B, 0xda00000000 + ((e[0] & 0x7fffffff) << 4), 12)
    if not st: return None
    prog = []; a = 0xe000000000 + (st[0] << 2)
    while not prog or prog[-1] != END:
        x = FF.words(B, a + 4 * len(prog), 1)
        if not x or len(prog) > 3000: return None
        prog.append(x[0])
    n = (e[2] >> 22 & 0x1f) * 4; code = []
    if e[1]:
        c = 0xda00000000 + (e[1] << 8) + (e[0] >> 31) * 0x80
        while len(code) < 12:
            x = FF.words(B, c + 4 * len(code), 1)
            if not x: break
            code.append(x[0])
            if x[0] >> 26 == 0x3d: break                       # its end: bit 26 of a DMA's word
    data = FF.words(B, 0xda00000000 + it[7][0], 28) or [] if 7 in it and it[7][0] and e[1] else []
    dma = [(x >> 13 & 0xfff, x & 0xfff) for x in data if x >> 28 in (1, 9) and x & 0xfff and not x & 0x1000 and x & 0x0c000000 == 0 and (x & 0xfff) <= 64]
    return dict(file=f, entry=e, start=st, iterators=FF.words(B, 0xda00000000 + e[3], n) if n else [], program=tuple(prog), code=code, dma=dma, state=it)




def main(words, dirs):
    base = {a.split('=')[0]: struct.unpack('<%dI' % (os.path.getsize(a.split('=')[1]) // 4), open(a.split('=')[1], 'rb').read()) for a in dirs if '=' in a}; dirs = [d for d in dirs if '=' not in d]
    files = [f for d in dirs for f in sorted(glob.glob(d + '/out/*.va.ta3d') + glob.glob(d + '/*.va.ta3d'))]; C = []
    for c in map(safe, files):
        if c: C.append(c)
    by = collections.defaultdict(list); codes = collections.defaultdict(collections.Counter); sizes = collections.defaultdict(collections.Counter); lengths = collections.Counter(); firsts = collections.Counter()
    for c in C:
        by[c['program']].append(c); codes[len(c['code'])][tuple(c['code'])] += 1; sizes[len(c['code'])][c['entry'][2] >> 27] += 1
        for r, n in c['dma']: lengths[n] += 1; firsts[r] += 1
    print(len(files), 'dumps,', len(C), 'read;', len(by), 'different programs'); print('DMA lengths in captures', dict(sorted(lengths.items()))); bad = 0
    h = lambda w: ' '.join('%08x' % x for x in w)
    for l in open(words):
        q = l.rstrip('\n').split('\t'); w = [[int(x, 16) for x in y.split(',') if x] for y in (q[2], q[3], q[4], q[5], q[6])]; entry, start, it, prog, code = w; dma = [tuple(map(int, x.split(':'))) for x in q[7].split(',') if x]; st = [int(x, 16) for x in q[8].split(',')]
        has = by.get(tuple(prog), []); say = []
        near = ''
        if not has and q[0] in base:
            has = by.get(base[q[0]], []); near = ' [made from]'
            say.append('program: ours, made from a captured one: see groupcheck.py' if has else 'NO CAPTURE of the program it is made from')
        elif not has:                                          # the nearest one of its length: which bits differ, and the words around the program against that capture's
            bits = lambda a, b: sum(bin(x ^ y).count('1') for x, y in zip(a, b)); same = [k for k in by if len(k) == len(prog)]
            if same:
                k = min(same, key=lambda k: bits(k, prog)); has = by[k]; near = ' [nearest]'
                say.append('program: nearest %s, %d bits differ: %s' % (os.path.basename(has[0]['file'])[:-8], bits(k, prog), '; '.join('word %d ours %08x captured %08x bits %s' % (i, x, y, [b for b in range(32) if (x ^ y) >> b & 1]) for i, (x, y) in enumerate(zip(prog, k)) if x != y)[:900]))
            else: say.append('NO CAPTURE of a program with %d words' % len(prog))
        if has:
            if not any(c['start'][1:] == start[1:12] for c in has): say.append('START ours %s, captured %s' % (h(start[1:]), h(has[0]['start'][1:])))
            n = len([1 for x in it if x]) and next((k + 2 for k in range(0, len(it), 2) if it[k + 1] >> 31), len(it))
            its = [c['iterators'][:n] for c in has]
            if it[:n] not in its:
                d = min(its, key=lambda c: sum(a != b for a, b in zip(c, it)) + abs(len(c) - n)); x = [a ^ b for a, b in zip(d, it[:n])]
                say.append('iterators differ in bits %s (ours %s, captured %s)' % (h(x), h(it[:n]), h(d)))
            if not any((c['entry'][2] ^ entry[2]) & 0x07ffffff == 0 for c in has): say.append('ENTRY word 2 ours %08x, captured %s' % (entry[2], ' '.join(sorted({'%08x' % c['entry'][2] for c in has}))))
            S = lambda c: [c['state'].get(k, [None])[0] for k in (0, 1, 17, 18, 21)] + [c['state'][8][0] >> 31]; mine = [st[0], st[1], st[3], st[4], st[5], st[2] >> 31]
            if mine not in [S(c) for c in has]:
                b = min(has, key=lambda c: sum(a != b for a, b in zip(S(c), mine)))
                say.append('state ' + '; '.join('%s live %s, captured %s' % (nm, '%08x' % a if a is not None else '-', '%08x' % y if y is not None else '-') for nm, a, y in zip(('item 0', 'item 1', 'item 17', 'item 18', 'item 21', 'item 8 bit 31'), mine, S(b)) if a != y))
        k = len([x for x in code if x])
        if code and tuple(code[:k]) not in codes[k]: say.append('CODE ours %s, no capture has it' % h(code[:k]))
        if entry[2] >> 27 not in sizes[k if code else 0]: say.append('ENTRY data size %d with %d DMAs: captures have %s' % (entry[2] >> 27, k, dict(sizes[k])))
        for r, n in dma:
            if n not in lengths: say.append('DMA of %d words: no capture' % n)
        hard = [x for x in say if x[0].isupper()]; bad += bool(hard)
        print('%s %-28s %3d words, %2d captures of it (%s)%s' % (q[0], q[1], len(prog), len(has), os.path.basename(has[0]['file'])[:-8] + near if has else '-', '' if say else ': every word as captured')); [print('    ' + x) for x in say]
    print(bad, 'programs with a word that no capture has, or without a capture')


def safe(f):
    try: return capture(f)
    except Exception: return None


if __name__ == '__main__': main(sys.argv[1], sys.argv[2:])
