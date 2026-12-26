#!/usr/bin/env python3
"""Run a captri capture batch on the phone, one run at a time (template; modelled on the cap2 run.py).

usage: runcap.py CAPDIR [--list | --dry] [--from NAME] [--jobs FILE] [--phone DIR] [--stop-on-fail]
    CAPDIR/jobs.txt   lines "<name> <mode> <captri args...>" (sh/gentex.py writes it); mode va | log | plain; or "<name> own <program> <args...>":
                      a program of ours, push/<program>, in place of captri. ITS GPU SUBMITS ARE OUR DRIVER'S: the standing yes for captures is not for them, it needs the user's word
    CAPDIR/push/      pushed as is to the phone folder: captri, vadump_gfx.so, fulllog_gfx.so, tex/<name>/*.spv
    CAPDIR/out/       per run: <name>.out (captri stdout+stderr), .va.ta3d/.va (va) or .log/.map/.map.ta3d (log)
    CAPDIR/runs.txt   the log (appended)
    --list  parse the jobs, check every dir= exists in push/ with the .spv captri will load; no adb at all
    --dry   as --list, and print the exact adb commands it would run; no adb at all
    --phone DIR      phone folder (default /data/local/tmp/smeltcap4)
    --stop-on-fail   also stop at the first FAIL picture (for batches where every run must PASS)
Also stops before a run when /Users/ecemnurerdem/idroid-build/PHONE-STOP exists (PHONE-RUNS.md standing approval).
Device: ANDROID_SERIAL must be set (passed as adb -s), so a second phone or an emulator is never used by mistake.

Before each run: iOS must be off (`ps -A -o NAME | grep -c ^libikernel` = 0), uptime read. Temperature (battery and
VIRTUAL-SKIN) is logged only, no limit. After each run: pull o/, delete it on the phone. Stops (and removes the phone
folder) on: iOS on, uptime going down (reboot), exit code >= 124 (timeout 124, signal 128+n), a Vulkan
VK_ERROR_DEVICE_LOST (-4) in the output, adb not answering, a failed push/pull. A FAIL picture alone does not stop.
After a program of ours any exit code but 0 stops too.
At the end (or on stop) the phone folder is removed with rm -rf and its absence is logged.
"""
import os, re, shlex, subprocess, sys, time

PHONE = '/data/local/tmp/smeltcap4'
PRE = {'va': 'LD_PRELOAD=./vadump_gfx.so VADUMP=o/{n}.va', 'log': 'LD_PRELOAD=./fulllog_gfx.so PVRLOG=o/{n}.log PVRDUMP=o/{n}.map', 'plain': '', 'own': ''}
STOPFILE = '/Users/ecemnurerdem/idroid-build/PHONE-STOP'
RUN_TIMEOUT = 30          # seconds, the phone-side `timeout` for one captri run
ADB_TIMEOUT = 120


def parse_jobs(path):
    jobs = []
    for i, l in enumerate(open(path), 1):
        l = l.strip()
        if not l or l.startswith('#'): continue
        f = l.split()
        if len(f) < 2 or f[1] not in PRE: raise SystemExit('%s:%d: bad job line: %s' % (path, i, l))
        if not re.fullmatch(r'[A-Za-z0-9_]+', f[0]): raise SystemExit('%s:%d: bad name %s' % (path, i, f[0]))
        jobs.append((f[0], f[1], f[2:]))
    names = [j[0] for j in jobs]
    if len(set(names)) != len(names): raise SystemExit('duplicate job names')
    return jobs


def check_push(push, jobs):
    bad = []
    for n, m, a in jobs:
        if m == 'own' and not (a and re.fullmatch(r'[A-Za-z0-9_]+', a[0]) and os.path.isfile(os.path.join(push, a[0]))): bad.append('%s: no program in push/' % n)
    jobs = [j for j in jobs if j[1] != 'own']
    for x in ('captri', 'vadump_gfx.so', 'fulllog_gfx.so') if jobs else ():
        if not os.path.isfile(os.path.join(push, x)): bad.append('missing push/' + x)
    for n, m, a in jobs:
        kv = dict(x.split('=', 1) for x in a)
        d = os.path.join(push, kv.get('dir', '.'))
        need = ['tri_vb.vert.spv' if kv.get('vb', '0') not in ('0', '') else 'tri.vert.spv', 'tri.frag.spv']
        for s in need:
            if not os.path.isfile(os.path.join(d, s)): bad.append('%s: missing %s' % (n, os.path.join(d, s)))
    return bad


class Phone:
    def __init__(self, serial, log, dry):
        self.serial, self.log, self.dry = serial, log, dry

    def adb(self, *a, t=ADB_TIMEOUT):
        cmd = ['adb', '-s', self.serial] + list(a)
        if self.dry: print('DRY', ' '.join(shlex.quote(x) for x in cmd)); return subprocess.CompletedProcess(cmd, 0, '', '')
        return subprocess.run(cmd, capture_output=True, text=True, timeout=t)

    def sh(self, c, t=ADB_TIMEOUT): return self.adb('shell', c, t=t)

    def state(self):
        """(uptime seconds, iOS process count, temperature text). Temperature is logged, never a limit."""
        r = self.sh('cat /proc/uptime; echo ios=$(ps -A -o NAME | grep -c ^libikernel); dumpsys battery | grep "  temperature:"; '
                    'dumpsys thermalservice | grep "mName=VIRTUAL-SKIN,"').stdout
        if self.dry: return 1.0, 0, 'dry'
        ios = re.search(r'ios=(\d+)', r)
        try: up = float(r.split()[0])
        except (ValueError, IndexError): up = None
        if up is None or not ios: raise RuntimeError('cannot read phone state: ' + r[:200])
        bat = re.search(r'temperature: (\d+)', r); skin = re.findall(r'mValue=([\d.]+)', r)
        t = 'bat %s skin %s' % ('%.1f' % (int(bat[1]) / 10) if bat else '?', skin[-1] if skin else '?')
        return up, int(ios[1]), t


def main():
    a = sys.argv[1:]
    if not a or a[0].startswith('-'): print(__doc__); return 2
    cap = os.path.abspath(a[0]); push = os.path.join(cap, 'push'); out = os.path.join(cap, 'out')
    jf = a[a.index('--jobs') + 1] if '--jobs' in a else os.path.join(cap, 'jobs.txt')
    jobs = parse_jobs(jf)
    if '--from' in a:
        k = [j[0] for j in jobs].index(a[a.index('--from') + 1]); jobs = jobs[k:]
    bad = check_push(push, jobs)
    modes = {}
    for j in jobs: modes[j[1]] = modes.get(j[1], 0) + 1
    print('%d jobs %s, %d problems' % (len(jobs), modes, len(bad)))
    for b in bad: print('  ' + b)
    if '--list' in a:
        for n, m, args in jobs: print('%-12s %-4s %s' % (n, m, ' '.join(args)))
        return 1 if bad else 0
    if bad: return 1
    dry = '--dry' in a
    global PHONE
    if '--phone' in a: PHONE = a[a.index('--phone') + 1]
    sof = '--stop-on-fail' in a
    serial = os.environ.get('ANDROID_SERIAL', 'DRY-SERIAL' if dry else '')
    if not serial: print('ANDROID_SERIAL is not set'); return 2
    os.makedirs(out, exist_ok=True)

    def log(s):
        s = time.strftime('%H:%M:%S ') + s; print(s, flush=True)
        if not dry: open(os.path.join(cap, 'runs.txt'), 'a').write(s + '\n')
    ph = Phone(serial, log, dry)

    def clean():
        try: log('phone folder removed: ' + ph.sh('rm -rf %s; ls -d %s 2>&1' % (PHONE, PHONE)).stdout.strip())
        except Exception as e: log('CLEAN FAILED %r' % e)

    def stop(s): log('STOP ' + s); clean(); sys.exit(1)

    try:
        up, ios, t = ph.state()
        if ios: stop('iOS is on')
        log('start: %d jobs, serial %s, uptime %.0f, %s' % (len(jobs), serial, up, t))
        ph.sh('rm -rf %s; mkdir -p %s/o' % (PHONE, PHONE))
        r = ph.adb('push', push + '/.', PHONE, t=600)
        if r.returncode: stop('push: ' + r.stderr.strip())
        ph.sh('cd %s; chmod 755 %s' % (PHONE, ' '.join(sorted({a[0] if m == 'own' else 'captri' for _, m, a in jobs}))))
        done = 0
        for n, m, args in jobs:
            if os.path.exists(STOPFILE): stop('PHONE-STOP file present')
            up0, ios, t = ph.state()
            if ios: stop('iOS is on')
            pre = PRE[m].format(n=n)
            c = '%s timeout %d ./%s%s' % (pre, RUN_TIMEOUT, '' if m == 'own' else 'captri ', ' '.join(shlex.quote(x) for x in args))
            r = ph.sh('cd %s; %s > o/%s.out 2>&1; echo exit=$?; (grep -hE "RESULT|FAIL|BAD|WORDS" o/%s.out; grep -h NOREAD o/%s.out) | head -4' % (PHONE, c, n, n, n),
                      t=RUN_TIMEOUT + 60).stdout.strip().replace('\n', ' | ')
            up1, ios1, _ = ph.state(); done += 1
            log('%s [%s %s] %s %s' % (n, m, ' '.join(args), t, r))
            p = ph.adb('pull', PHONE + '/o/.', out, t=600)
            if p.returncode: stop('pull: ' + p.stderr.strip())
            ph.sh('rm -f %s/o/*' % PHONE)
            if dry: continue
            if up1 < up0: stop('phone rebooted (uptime %.0f -> %.0f)' % (up0, up1))
            if ios1: stop('iOS came up during the run')
            x = re.search(r'exit=(\d+)', r)
            if not x: stop('no exit code from the phone: ' + r[:200])
            if int(x[1]) >= 124: stop('timeout or signal: exit %s' % x[1])
            if m == 'own' and int(x[1]): stop('a program of ours ended with exit %s: %s' % (x[1], r[:200]))
            if re.search(r'FAIL \S.* -4\b', r): stop('VK_ERROR_DEVICE_LOST')
            if sof and (re.search(r'\bFAIL\b|BAD', r) or int(x[1])): stop('unexpected picture or exit: ' + r[:200])
        log('ALL DONE %d runs' % done); clean()
    except subprocess.TimeoutExpired: stop('phone does not answer')
    except RuntimeError as e: stop(str(e))
    return 0


if __name__ == '__main__':
    sys.exit(main())
