#!/usr/bin/env python3
"""lumaread.py CAPDIR: the CDM control stream of each compute capture (*.va of vadump_gfx.so), and the score of CAPDIR/pred.json where there is one
(gencapluma.py writes it before the run). Prints words of the stream only, no program.
A stream is blocks of 8 words from the first shared-data block (word 6 = 0x020000xx) on, to the second of the two last ones (word 0 = 0xd8000002)."""
import glob, json, os, struct, sys


def bufs(path):
    d = open(path, 'rb').read(); at = 0
    while at + 24 <= len(d):
        va, n, fl = struct.unpack_from('<QQQ', d, at); at += 24
        yield va, struct.unpack_from('<%dI' % (len(d[at:at + n]) // 4), d, at); at += n


def stream(path):
    """(address, blocks). None: no stream, or more than one place that looks like one."""
    found = []
    for va, w in bufs(path):
        if va >> 32 != 0x80: continue
        i = 0
        while i + 8 <= len(w):
            if w[i] and w[i + 6] & 0xffffff00 == 0x02000000:
                b = []; j = i
                while j + 8 <= len(w) and len(b) < 40:
                    b.append(list(w[j:j + 8])); j += 8
                    if b[-1][0] == 0xd8000002: break
                if b[-1][0] == 0xd8000002: found.append((va + 4 * i, b)); i = j; continue
            i += 8
    return found[0] if len(found) == 1 else None


def kernels(blocks):
    """The dispatches' own blocks: those behind the first that are neither shared data nor the end."""
    return [b for b in blocks if b[6] >> 24 != 0x02 and b[0] >> 24 not in (0xc8, 0xd8)]


def main():
    if len(sys.argv) != 2: print(__doc__); return 2
    cap = sys.argv[1]; pj = os.path.join(cap, 'pred.json')
    pred = json.load(open(pj)) if os.path.exists(pj) else {}
    right = wrong = 0
    for p in sorted(glob.glob(os.path.join(cap, 'out', '*.va'))):
        n = os.path.basename(p)[:-3]; s = stream(p)
        if not s: print('%s: NO STREAM' % n); continue
        print('%s: %#x, %d blocks' % (n, s[0], len(s[1])))
        for b in s[1]: print('   ' + ' '.join('%08x' % x for x in b))
        for c in pred.get(n, []):
            if 'blocks' in c:
                good = len(s[1]) == c['blocks']; right += good; wrong += not good
                print('   %s %d blocks predicted, got %d  (%s)' % ('RIGHT' if good else 'WRONG', c['blocks'], len(s[1]), c['rule'])); continue
            got = kernels(s[1]); k = c['kernel']
            v = (got[k][c['word']] & int(c['mask'], 16)) if k < len(got) else None
            good = v == int(c['value'], 16); right += good; wrong += not good
            print('   %s kernel %d word %d & %s: predicted %s, got %s  (%s)' % ('RIGHT' if good else 'WRONG', k, c['word'], c['mask'], c['value'], None if v is None else '%#x' % v, c['rule']))
    if pred:
        missing = [n for n in pred if not os.path.exists(os.path.join(cap, 'out', n + '.va'))]
        print('SCORE %d right, %d wrong; not captured: %s' % (right, wrong, ' '.join(missing) or 'none'))
    return 0


if __name__ == '__main__': sys.exit(main())
