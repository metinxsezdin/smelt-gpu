#!/usr/bin/env python3
"""levelpic: does the GPU put a chain of levels into the texture unit's own order as `uimips::place` does on the CPU (`platform/src/uilevels.rs`), byte for byte, and what does it cost?
usage: genlevelpic.py table PKG              PKG/chains.txt, for the maker of the jobs (SMELT_LEVELPIC=PKG, test jobs_of_the_levels_for_the_phone)
       genlevelpic.py bar PKG BINARY COMMIT  after the maker: holds the jobs' own words against the bar, then writes pred.txt, README.txt, jobs.txt, run.sh and the sums: frozen
       genlevelpic.py read PKG               judges PKG/out/NAME.bin and the times in PKG/out/log.txt
       genlevelpic.py test PKG               the reader against pictures it must and must not pass
The order is written here once more, from UICAP-NOTES section 7 and the head of uimips.rs, and not taken from our code: what the GPU drew is held against this file's own bytes."""
import hashlib, os, re, shutil, struct, sys
import numpy as np
HERE = os.path.dirname(os.path.abspath(__file__))
# name, target, width, height, levels: iOS's own chains (run1); after each its readings there, of 1,887
CHAINS = [('1-rows-104x32', 'rows', 104, 32, 3), ('2-104x32', 'placed', 104, 32, 3), ('3-124x128', 'placed', 124, 128, 4), ('4-36x128', 'placed', 36, 128, 4), ('5-224x336', 'placed', 224, 336, 4),
          ('6-256x256', 'placed', 256, 256, 5), ('7-512x224', 'placed', 512, 224, 6), ('8-448x960', 'placed', 448, 960, 5)]
ROWS = ['2-104x32', '7-512x224']                     # the two of a row of Settings
FILL = 0x5a5a5a5a
up = lambda n: 1 if n < 2 else 1 << (n - 1).bit_length(); lg = lambda n: n.bit_length() - 1; at_least = lambda n, l: max(n >> l, 1)


def order(w, h):
    """where texel (x, y) of a picture of w by h lies: the bits of x and y in turn, x first, for the sides rounded up to powers of two; the longer side's rest above"""
    p, q = lg(up(w)), lg(up(h)); m = min(p, q); y, x = np.mgrid[:h, :w]; i = ((x >> m) << 2 * m) + ((y >> m) << 2 * m)
    for k in range(m): i = i + ((x >> k & 1) << 2 * k) + ((y >> k & 1) << 2 * k + 1)
    return i


def texels(w, h, n):
    """the levels' texels, row by row, each another word: what the maker puts into the job"""
    c = sum(at_least(w, l) * at_least(h, l) for l in range(n)); return (np.arange(1, c + 1, dtype=np.uint64) * 0x9e3779b1 & 0xffffffff).astype(np.uint32)


def placed(w, h, n, blocks=False):
    """the chain as the texture unit reads it. blocks: each level in the order of its block and not of its own size, which is wrong where a side is no more than half of it"""
    t, at, out, k = texels(w, h, n), 0, np.zeros(sum(max(up(w) >> l, 1) * max(up(h) >> l, 1) for l in range(n)), np.uint32), 0
    for l in range(n):
        lw, lh, bw, bh = at_least(w, l), at_least(h, l), max(up(w) >> l, 1), max(up(h) >> l, 1)
        i = order(bw, bh)[:lh, :lw] if blocks else order(lw, lh); out[at + i] = t[k:k + lw * lh].reshape(lh, lw); k += lw * lh; at += bw * bh
    return out


def wanted(how, w, h, n, size):
    """the words of the target's memory that are looked at"""
    p = placed(w, h, n)
    if how == 'placed': return p
    # The same picture in rows: pixel (x, y) is the texel that lies where the order has (x, y).
    i = order(*size); q = np.concatenate([p, np.zeros(max(0, i.max() + 1 - len(p)), np.uint32)]); return q[i].reshape(-1)


def size(d, name): f = open(d + '/jobs/%s/size.txt' % name).read().split(); return (int(f[0]), int(f[1])), f[2], int(f[3])


def judge(b, how, w, h, n, wh):
    """(word, what is said)"""
    t = wanted(how, w, h, n, wh)
    if len(b) != 4 * len(t): return 'WRONG', '%d bytes, not %d' % (len(b), 4 * len(t))
    g = np.frombuffer(b, np.uint32); bad = g != t
    if (g == FILL).all(): return 'DROPPED', 'the target is as it was filled: the job drew nothing'
    if not bad.any(): return 'RIGHT', 'all %d bytes, %d texels and %d zeros between them' % (len(b), int((t != 0).sum()), int((t == 0).sum()))
    say = ['%d of %d words are others, the first at %#x: %08x for %08x' % (bad.sum(), len(t), 4 * int(np.argmax(bad)), g[np.argmax(bad)], t[np.argmax(bad)])]
    if (g == FILL).any(): say.append('%d still filled' % (g == FILL).sum())
    if how == 'placed':
        for what, other in (('the same picture in rows', lambda: wanted('rows', w, h, n, wh)), ('each level in its block\'s order', lambda: placed(w, h, n, True))):
            o = other(); k = min(len(o), len(g))
            if (o[:k] == g[:k]).all(): say.append('IT IS ' + what)
        near = np.isin(g[bad], t); say.append('%d of the wrong words are the chain\'s own, elsewhere' % near.sum())
    return 'WRONG', '; '.join(say)


def cost(name):
    """what a job is expected to take of the GPU in a busy queue at 396 MHz, by figures that are there (SHARED-TARGETS.md): us, from and to"""
    _, _, w, h, n = next(c for c in CHAINS if c[0] == name); px = sum(at_least(w, l) * at_least(h, l) for l in range(n)); tiles = SIZE[name][0][0] * SIZE[name][0][1] / 1024
    return 58 + 0.153 * tiles + px * 0.4e-3, 108 + 0.153 * tiles + px * 1.5e-3


def read(d):
    ok, log = [], open(d + '/out/log.txt', errors='replace').read() if os.path.exists(d + '/out/log.txt') else ''
    for name, how, w, h, n in CHAINS:
        p = d + '/out/%s.bin' % name
        if not os.path.exists(p): print('%s: NOT RUN' % name); ok.append(False); continue
        word, say = judge(open(p, 'rb').read(), how, w, h, n, size(d, name)[0]); print('%s: %s: %s' % (name, word, say)); ok.append(word == 'RIGHT')
    print('THE ORDER: %s' % ('PASSED: every chain byte for byte' if all(ok) else 'NOT PASSED: %d of %d right' % (sum(ok), len(ok))))
    arms = {m[1]: tuple(map(int, m.groups()[1:])) for m in re.finditer(r'^ARM (\S+): (\d+) us a job at the median \((\d+) to (\d+)\)', log, re.M)}
    clocks = set(re.findall(r'^row: \S+ counted: .*clock (.*) to (.*) MHz', log, re.M))
    for r in ROWS: print('%s in a row: %s' % (r, '%d us a job at the median (%d to %d)' % arms[r] if r in arms else 'not measured'))
    if all(r in arms for r in ROWS):
        both = sum(arms[r][0] for r in ROWS); print('THE COST: both chains of a row of Settings %d us: %s; the clock: %s' % (both, 'NOT HELD against the lines: another clock' if clocks != {('Some(396)', 'Some(396)')} else 'WORTH IT' if both <= 1000 else 'IT ENDS THE PLAN' if both > 3000 else 'BETWEEN: worth it only where Vulkan waits longer today', sorted(clocks)))
    return all(ok)


PRED = """Frozen before the run. Asked: does the GPU, told to store a cleared BGRA8 target in the texture unit's own order (3D +0xf8/+0xfc: two logarithms and bit 22, captured in capui1 g_* with the vendor's driver),
put a chain of levels where uimips::place puts it?

THE BAR, for each of the eight jobs: every byte of the chain's memory is the one this script reckons, the zeros between the levels too. One byte off, and that job is WRONG; one job wrong, and the order has NOT PASSED.
The target is filled with 5a before each job, so a dropped job is seen, and a pixel nobody wrote.
  1-rows-104x32   the CONTROL: the same draws into rows. If this one is wrong the fault is in the draws, the pipeline or the texels, and says nothing about the order
  2-104x32        434 of 1,887 readings in run1 (nearly every row of Settings): 12 rectangles, the least target
  3-124x128       a width that is no power of two; a target wider than high
  4-36x128        its last level is 4x16 in a block of 8x16: the order of the level's own size, not of its block's
  5-224x336       more rows than columns
  6-256x256       square levels, five
  7-512x224       every row of Settings: six levels, 12 rectangles
  8-448x960       the largest: a target higher than wide, whose height is no power of two
EXPECTED: all eight RIGHT. If 1 is right and 2 to 8 are the picture in rows, the two words do not do what the captures say. If 8 alone is wrong, a height between two powers of two is the cause (it was captured once,
112x168). If 4 alone is wrong and is 'each level in its block's order', the reading of the last level is.

THE COST. Rows of six of 2-104x32 and of 7-512x224, the distance between the ends of two 3Ds, 10 of them counted for each. Expected at 396 MHz, from the floor of a job in a busy queue (58 to 108 us, `plug`), 0.153 us a
tile that is cleared and stored (`sizes`) and 0.4 to 1.5 ns a pixel (a guess; a blur of 13 texels took 5.5): %s.
  both together up to 1,000 us    worth it: the CPU's way is reckoned at 3,000 us a row, all of it while Vulkan waits
  over 3,000 us                   it ends the plan
  between                         said, and for the coordinator to weigh
  another clock than 396 MHz      the figures are given with it, and are not held against the lines above
A picture in a row that is not the one the job drew alone ends the run (exit 5) and is a fault of ours.

NOT ASKED: levels that lie in landing buffers, with rows of their length or of 3,120 bytes (landrows, lodpic2 [phone] read such pictures); a job that waits for the jobs that drew the levels, and a reader that waits for this one;
iOS beside us; RGBA16F, which was never captured uncompressed in this order as a target and stays refused (`levels-format`, 5 of 1,887 readings).
"""
README = """levelpic: a chain of levels put into the texture unit's own order by the GPU. NOT run. The bar is pred.txt; read it first.
Written by pvr/sh/genlevelpic.py; the jobs by the maker in platform/src/uilevels.rs (%s).
WHY. In a whole row one or two passes read several levels that the row drew. Today the CPU waits for them, places them and writes them while Vulkan waits (SHARED-TARGETS.md 18, groups). With this pass nobody waits.
WHAT IT SUBMITS: 44 GPU SUBMITS OF OURS by our own driver (jobs.txt), none by the vendor's, in one process of ui_levels, iOS off, no retry: eight jobs alone, one after the other, then three rows of six for two of them.
What draws is iOS's own program for a picture as it is (70bf2a), which ran on the phone in our jobs before (inplace). New is the target: two words of the 3D command that no job of ours had.
WHAT COULD GO WRONG: the GPU writes the target's memory in an order we did not mean. The target's memory is that of both sides rounded up to powers of two, so any order of the target's own
pixels stays inside it, rows too; it is ours alone.
TIME LIMITS: a fence later than 5 ms after the kick, or later than 20 ms with the kick itself, counts as a hang and ends the run; the process has 60 s. About 30 seconds in all.
IT NEEDS THE USER'S YES before it runs. run.sh looks for a dark screen before it begins. iOS's program is in the jobs, no picture of iOS's: this folder never goes into git all the same.
RUN (coordinator only, iOS off, the phone LOCKED):  sh $PVRSP/levelpic/run.sh     once; it takes the phone's lock itself, moves PHONE-STOP aside and back.
THE BAR, any time after:  python3 $PVRSP/levelpic/genlevelpic.py read $PVRSP/levelpic
"""
RUN = r"""#!/bin/sh
# run.sh: ui_levels once, iOS off, the phone locked and dark: 44 submits of ours in one process, ended by the first thing that is not as it must be. README.txt; pred.txt has the bar. After sizes/run.sh.
. /Users/ecemnurerdem/idroid-build/pvr-scratchpad-2026-12-17/env.sh; T=$PVRSP/hybrid/shadow1/tools; export PVRSP ANYLOCK=1 ANDROID_SERIAL=${ANDROID_SERIAL:-$(sh $T/run/serial.sh)}
[ -n "$PHONE_SINGLE" ] || { export PHONE_SINGLE=1; exec /usr/bin/lockf -k "$PVRSP/locks/phone.run" sh "$0" "$@"; }
B=/Users/ecemnurerdem/idroid-build; D=$PVRSP/levelpic; O=$D/out; P=/data/local/tmp/smelt-levelpic; J="@NAMES@"
[ ! -e $O ] || { echo "NOT RUN: it ran before"; exit 1; }
(cd $D && shasum -a 256 -c SHA256SUMS >/dev/null) || { echo "NOT RUN: a frozen file changed"; exit 1; }
sh $T/run/pre.sh >/dev/null || { echo "NOT RUN: the phone is not ready"; exit 1; }
LOCKED=
back() { [ -e $B/PHONE-STOP ] || mv $B/PHONE-STOP.aside $B/PHONE-STOP; [ -z "$LOCKED" ] || $B/phonelock.sh release levelpic; }; trap back EXIT; trap 'exit 1' INT TERM HUP
mv $B/PHONE-STOP $B/PHONE-STOP.aside && $B/phonelock.sh take levelpic 10 || exit 1; LOCKED=1
F="ui_levels pm4/tri.cmd pm4/tri_va.bin"; for j in $J; do F="$F jobs/$j/tri.cmd jobs/$j/tri_va.bin jobs/$j/size.txt"; done
adb shell "mkdir -p $P/pm4 $P/out; for j in $J; do mkdir -p $P/jobs/\$j; done" || { echo "NOT RUN: no folder on the phone"; exit 1; }
for f in $F; do adb push $D/$f $P/$f >/dev/null || { echo "NOT RUN: push failed"; exit 1; }; done; adb shell "chmod 755 $P/ui_levels"
[ "$(adb shell "cd $P && cat $F | sha256sum" | cut -c1-64)" = "$(cd $D && cat $F | shasum -a 256 | cut -c1-64)" ] || { echo "NOT RUN: what arrived is not what was sent"; exit 1; }
sh $PVRSP/hybrid/sources/dark.sh || { echo "NOT RUN: the screen is lit"; exit 1; }
[ "$(adb shell 'ps -A | grep -cE "libikernel|gpuhost"' | tr -d '\r')" = 0 ] || { echo "NOT RUN: iOS is on"; exit 1; }
up=$(adb shell 'cut -d. -f1 /proc/uptime' | tr -d '\r'); [ -n "$up" ] || { echo "NOT RUN: no uptime"; exit 1; }; mkdir -p $O
perl -e 'alarm 90; exec @ARGV' adb shell "cd $P && timeout -s KILL 60 ./ui_levels --row=@ROWS@ pm4 jobs out $J; echo exit=\$?" > $O/log.txt 2>&1
grep -aE '^(job|ALONE|row:|ARM|RESULT|ui_levels)|OVER|exit=' $O/log.txt | cut -c1-260
sleep 2; up2=$(perl -e 'alarm 20; exec @ARGV' adb shell 'cut -d. -f1 /proc/uptime' | tr -d '\r'); echo "uptime $up -> ${up2:-NO ANSWER}"
[ "${up2:-0}" -ge "$up" ] || { echo "STOP: THE PHONE RESTARTED OR IS GONE"; exit 4; }
for j in $J; do adb pull $P/out/$j.bin $O/$j.bin >/dev/null 2>&1 || echo "$j: no picture"; done; adb shell "rm -r $P"
python3 $D/genlevelpic.py read $D | tee $O/read.txt; grep -q 'exit=0' $O/log.txt && grep -q '^THE ORDER: PASSED' $O/read.txt
"""
SIZE = {}
sha = lambda p: hashlib.sha256(open(p, 'rb').read()).hexdigest()


def bar(d, binary, commit):
    if os.path.exists(d + '/out'): raise SystemExit('it ran: nothing is written anew')
    for name, how, w, h, n in CHAINS:
        SIZE[name] = size(d, name); wh, was, count = SIZE[name]; t = wanted(how, w, h, n, wh); b = np.fromfile(d + '/jobs/%s/words.bin' % name, np.uint32)
        # What the finished job's own words say must be what the bar asks for; the maker's side is Rust, this one is not.
        if was != how or count != 4 * len(t) or not (b[:len(t)] == t).all(): raise SystemExit('%s: the job does not say what the bar asks' % name)
        print('%s: target %dx%d, %d bytes: the job\'s words say what the bar asks' % (name, *wh, count))
    shutil.copy2(__file__, d + '/genlevelpic.py') if os.path.abspath(__file__) != os.path.abspath(d + '/genlevelpic.py') else None
    shutil.copy2(binary, d + '/ui_levels'); os.makedirs(d + '/pm4', exist_ok=True)
    for f in ('tri.cmd', 'tri_va.bin'): shutil.copy2(os.environ['PVRSP'] + '/ios3pm/pm4/' + f, d + '/pm4/' + f)
    names = [c[0] for c in CHAINS]; expect = '; '.join('%s %d to %d us' % (r, *cost(r)) for r in ROWS)
    text = {'pred.txt': PRED % expect, 'README.txt': README % commit, 'COMMIT': commit + '\n', 'run.sh': RUN.replace('@NAMES@', ' '.join(names)).replace('@ROWS@', ','.join(ROWS)),
            'jobs.txt': '# levelpic: every submit, in order; all of ours, in one process of ui_levels. Name, target, the chain, times\n' + ''.join('%s %s %dx%d levels=%d target=%dx%d x1\n' % (c[0], c[1], *c[2:5], *SIZE[c[0]][0]) for c in CHAINS)
            + ''.join('%s in rows of six: x6, not counted; x6; x6\n' % r for r in ROWS)}
    for f, t in text.items(): open(d + '/' + f, 'w').write(t)
    files = ['ui_levels', 'genlevelpic.py', 'chains.txt', 'pred.txt', 'README.txt', 'jobs.txt', 'COMMIT', 'run.sh', 'pm4/tri.cmd', 'pm4/tri_va.bin'] + ['jobs/%s/%s' % (n, f) for n in names for f in ('tri.cmd', 'tri_va.bin', 'size.txt')]
    open(d + '/SHA256SUMS', 'w').write(''.join('%s  %s\n' % (sha(d + '/' + f), f) for f in files)); print('frozen:', sha(d + '/SHA256SUMS'), '; expected', expect)


def test(d):
    """the reader against the right picture and seven wrong ones, for every job"""
    n_ = 0
    for name, how, w, h, n in CHAINS:
        wh = size(d, name)[0]; t = wanted(how, w, h, n, wh); j = lambda a: judge(a.astype(np.uint32).tobytes(), how, w, h, n, wh)[0]
        one = t.copy(); one[len(t) // 2] ^= 1; zero = t.copy(); zero[np.flatnonzero(t)[-1]] = 0; hole = t.copy()
        if (t == 0).any(): hole[np.flatnonzero(t == 0)[0]] = FILL
        else: hole[0] = FILL
        other = wanted('rows' if how == 'placed' else 'placed', w, h, n, wh); other = np.resize(other, len(t)); swapped = ((t & 0xff) << 16) | (t >> 16 & 0xff) | (t & 0xff00ff00)
        cases = [(t, 'RIGHT'), (one, 'WRONG'), (zero, 'WRONG'), (hole, 'WRONG'), (other, 'WRONG'), (swapped, 'WRONG'), (np.full(len(t), FILL), 'DROPPED'), (t[:-1], 'WRONG')]
        if name == '4-36x128': cases.append((placed(w, h, n, True), 'WRONG'))
        for a, want in cases: assert j(a) == want, (name, want); n_ += 1
    print('the reader: %d pictures judged as they must be' % n_)


if __name__ == '__main__':
    what, d, *rest = sys.argv[1:]; d = os.path.abspath(d)
    if what == 'table': os.makedirs(d, exist_ok=True); open(d + '/chains.txt', 'w').write(''.join('%s %s %d %d %d\n' % c for c in CHAINS))
    elif what == 'bar': bar(d, *rest)
    elif what == 'read': sys.exit(0 if read(d) else 1)
    elif what == 'test': test(d)
