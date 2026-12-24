#!/usr/bin/env python3
"""livemods.py DIR [LOG...] [-v]: the modules the running iDroid hands to the vendor's driver (M2V_DUMP_SPIRV=DIR: HANDLE.spv each; LOG: files with its lines
"metal2vulkan: pipeline: modules [...]" and "metal2vulkan: device: ..."). They are iOS's shaders: never in git, and only counts and settings are printed.

For each kind of fragment module: capabilities, execution modes (the float controls), and how halves are computed: products in 16 and in 32 bits, conversions down and up,
OpQuantizeToF16, what is decorated NoContraction or RelaxedPrecision; pipelines by their modules; what was lost (a line names a handle without a file)."""
import collections, glob, os, re, struct, sys
OP = {17: 'Capability', 16: 'ExecutionMode', 15: 'EntryPoint', 22: 'TypeFloat', 23: 'TypeVector', 71: 'Decorate', 72: 'MemberDecorate', 133: 'FMul', 129: 'FAdd', 131: 'FSub', 136: 'FDiv', 115: 'FConvert', 116: 'QuantizeToF16', 12: 'ExtInst', 11: 'ExtInstImport',
      87: 'SampleImplicit', 88: 'SampleExplicit', 95: 'Fetch', 98: 'ImageRead', 142: 'VectorTimesScalar'}
CAP = {1: 'Shader', 9: 'Float16', 10: 'Float64', 11: 'Int64', 22: 'Int16', 39: 'Int8', 4433: 'StorageBuffer16', 4434: 'Uniform16', 4435: 'PushConstant16', 4436: 'InputOutput16', 4464: 'DenormPreserve', 4465: 'DenormFlushToZero', 4466: 'SignedZeroInfNanPreserve', 4467: 'RoundingModeRTE',
       4468: 'RoundingModeRTZ', 5302: 'RuntimeDescriptorArray', 5347: 'PhysicalStorageBufferAddresses', 50: 'ImageQuery'}
MODE = {4459: 'DenormPreserve', 4460: 'DenormFlushToZero', 4461: 'SignedZeroInfNanPreserve', 4462: 'RoundingModeRTE', 4463: 'RoundingModeRTZ'}


def read(path):
    b = open(path, 'rb').read(); w = struct.unpack('<%dI' % (len(b) // 4), b[:len(b) // 4 * 4])
    if len(w) < 5 or w[0] != 0x07230203: raise ValueError('not SPIR-V')
    i, m = 5, dict(stage=None, entry='', caps=set(), modes=set(), n=collections.Counter(), words=len(w), offsets=[]); width, comp, deco, kind = {}, {}, collections.defaultdict(set), {}
    while i < len(w):
        n, op = w[i] >> 16, w[i] & 0xffff; a = w[i + 1:i + n]
        if not n: raise ValueError('a length of 0')
        i += n; k = OP.get(op)
        if k == 'Capability': m['caps'].add(CAP.get(a[0], str(a[0])))
        elif k == 'EntryPoint': m['stage'] = {0: 'vertex', 4: 'fragment', 5: 'kernel'}.get(a[0], a[0]); m['entry'] = struct.pack('<%dI' % (len(a) - 2), *a[2:]).split(b'\0')[0].decode('utf-8', 'replace')
        elif k == 'ExecutionMode' and a[1] in MODE: m['modes'].add('%s %d' % (MODE[a[1]], a[2]))
        elif k == 'TypeFloat': width[a[0]] = a[1]
        elif k == 'TypeVector': comp[a[0]] = a[1]
        elif k == 'Decorate' and a[1] in (0, 42): deco[a[0]].add({0: 'relaxed', 42: 'nocontraction'}[a[1]])
        elif k in ('FMul', 'FAdd', 'FSub', 'FDiv', 'FConvert', 'QuantizeToF16', 'VectorTimesScalar', 'SampleImplicit', 'SampleExplicit', 'Fetch', 'ImageRead'):
            bits = width.get(comp.get(a[0], a[0])); name = k if k[:6] == 'Sample' or k in ('Fetch', 'ImageRead', 'QuantizeToF16') else '%s%s' % (k, bits); m['n'][name] += 1; kind[a[1]] = name
    for x, d in deco.items():
        for y in d:
            if x in kind: m['n']['%s %s' % (kind[x], y)] += 1
    return m


def logs(paths):
    dev, pipes = set(), []
    for p in paths:
        for l in open(p, errors='replace'):
            if 'metal2vulkan: device:' in l: dev.add(l.split('metal2vulkan: device:')[1].strip())
            q = re.search(r'metal2vulkan: pipeline: modules \[(.*?)\] colors \[(.*?)\]', l)
            if q: pipes.append((re.findall(r'"?([0-9a-f]+):(0x[0-9a-f]+)', q.group(1)), q.group(2)))
    return dev, pipes


def main(a):
    v = '-v' in a; a = [x for x in a if x != '-v']; M, bad = {}, []
    for f in sorted(glob.glob(a[0] + '/*.spv')):
        try: M[os.path.basename(f)[:-4]] = read(f)
        except (ValueError, struct.error, IndexError) as e: bad.append('%s (%s)' % (os.path.basename(f), e))
    dev, pipes = logs(a[1:]); print(len(M), 'modules', dict(collections.Counter(m['stage'] for m in M.values())), 'not read:', bad or 'none')
    for d in sorted(dev): print('device:', d)
    if a[1:]:
        named = {h for p, _ in pipes for h, _ in p}; print(len(pipes), 'pipelines made, handles named', len(named), 'without a file', len(named - set(M)), '; a handle named by more than one pipeline', sum(n > 1 for n in collections.Counter(h for p, _ in pipes for h, _ in p).values()))
    G = collections.defaultdict(list)
    for h, m in M.items():
        if m['stage'] == 'fragment': G[tuple(sorted(m['modes'])), tuple(sorted(m['caps']))].append(m)
    for (modes, caps), L in sorted(G.items(), key=lambda x: -len(x[1])):
        n = sum((m['n'] for m in L), collections.Counter()); print('--- %d fragment modules; float controls: %s; capabilities: %s' % (len(L), ', '.join(modes) or 'none', ', '.join(caps))); print('   ', ', '.join('%s %d' % x for x in sorted(n.items())))
        if v:
            for (e, k), q in collections.Counter((m['entry'], tuple(sorted((x, y) for x, y in m['n'].items() if ' ' not in x))) for m in L).most_common(30): print('     %3d %s %s' % (q, e[:40], dict(k)))


if __name__ == '__main__':
    if len(sys.argv) < 2: sys.exit(__doc__)
    main(sys.argv[1:])
