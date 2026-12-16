#!/usr/bin/env python3
"""Decode a fulllog.c capture with the public DDK bridge headers.

usage: bridgedec.py HEADERS_DIR LOG [--table]
HEADERS_DIR: a checkout holding generated/volcanic/*/common_*_bridge.h, services/include/pvr_bridge.h
and services/include/rgx_bridge.h (TI ti-img-rogue-driver, branch linuxws/wrynose/k6.18/26.1.6967606).
Header text is only parsed for names and field types, never executed.
"""
import glob, re, sys, os

SIZES = {'IMG_UINT64': 8, 'IMG_INT64': 8, 'IMG_HANDLE': 8, 'IMG_DEV_VIRTADDR': 8, 'IMG_DEVMEM_SIZE_T': 8,
         'IMG_DEVMEM_OFFSET_T': 8, 'IMG_DEVMEM_ALIGN_T': 8, 'PVRSRV_MEMALLOCFLAGS_T': 8, 'IMG_DEVMEM_LOG2ALIGN_T': 4,
         'IMG_UINT32': 4, 'IMG_INT32': 4, 'PVRSRV_ERROR': 4, 'PVRSRV_FENCE': 4, 'PVRSRV_TIMELINE': 4,
         'IMG_PID': 4, 'PVRSRV_DEVICE_DEBUG_INFO': 4, 'IMG_UINT16': 2, 'IMG_INT16': 2, 'IMG_UINT8': 1,
         'IMG_INT8': 1, 'IMG_CHAR': 1, 'IMG_BYTE': 1, 'IMG_BOOL': 1, 'IMG_DEVMEM_LOG2ALIGN_T': 4,
         'PVRSRV_TL_TRANSPORT_PROTOCOL': 4, 'PVRSRV_SYNC_POINT_INFO': 4, 'RGX_CONTEXT_PRIORITY': 4}

def groups(hdir):
    g = {}
    for f in ['services/include/pvr_bridge.h', 'services/include/rgx_bridge.h']:
        for m in re.finditer(r'#define PVRSRV_BRIDGE_([A-Z0-9]+) +(\d+)UL', open(os.path.join(hdir, f)).read()):
            g[m.group(1)] = int(m.group(2))
    return g

def parse(hdir):
    gnum, calls = groups(hdir), {}
    for f in glob.glob(os.path.join(hdir, 'generated/volcanic/*/common_*_bridge.h')):
        t = open(f).read().replace('\\\n', ' ')
        for m in re.finditer(r'#define PVRSRV_BRIDGE_([A-Z0-9]+)_([A-Z0-9_]+)\s+PVRSRV_BRIDGE_\1_CMD_FIRST\s*\+\s*(\d+)', t):
            grp, name, fn = m.group(1), m.group(2), int(m.group(3))
            if grp not in gnum: continue
            st = {}
            for kind in ('IN', 'OUT'):
                sm = re.search(r'struct PVRSRV_BRIDGE_%s_%s_TAG \{(.*?)\}' % (kind, name), t, re.S)
                fields = []
                for line in (sm.group(1).split(';') if sm else []):
                    line = line.strip()
                    if not line: continue
                    typ, var = line.rsplit(None, 1)
                    ptr = '*' in typ or var.startswith('*')
                    typ = typ.replace('*', '').strip(); var = var.lstrip('*')
                    sz = 8 if ptr else SIZES.get(typ, None)
                    if sz is None: sz = 4; typ += '(?)'
                    fields.append((typ + ('*' if ptr else ''), var, sz))
                st[kind] = fields
            calls[(gnum[grp], fn)] = (grp + '.' + name, st)
    return calls

def decode(fields, hexs):
    b = bytes.fromhex(hexs); o = 0; out = []
    for typ, var, sz in fields:
        v = int.from_bytes(b[o:o + sz], 'little') if o + sz <= len(b) else None
        out.append('%s=%s' % (var, 'MISSING' if v is None else hex(v))); o += sz
    return ' '.join(out), o

def main():
    hdir, log = sys.argv[1], sys.argv[2]
    calls = parse(hdir)
    if '--table' in sys.argv:
        for k in sorted(calls):
            n, st = calls[k]
            print('%d.%d %s in=%d out=%d' % (k[0], k[1], n, sum(f[2] for f in st['IN']), sum(f[2] for f in st['OUT'])))
        return
    for line in open(log):
        m = re.search(r'BR (\d+)\.(\d+) in=(\d+) out=(\d+) IN=([0-9a-f]*) .*OUT=([0-9a-f]*)', line)
        if not m: print(line.rstrip()[:160]); continue
        k = (int(m.group(1)), int(m.group(2)))
        if k not in calls: print('%d.%d UNKNOWN %s' % (k[0], k[1], line[:120])); continue
        n, st = calls[k]
        di, si = decode(st['IN'], m.group(5)); do, so = decode(st['OUT'], m.group(6))
        warn = '' if (si, so) == (int(m.group(3)), int(m.group(4))) else ' SIZE_MISMATCH(hdr %d/%d)' % (si, so)
        print('%s %d.%d %s%s\n    IN  %s\n    OUT %s' % (line.split()[0], k[0], k[1], n, warn, di, do))

main()
