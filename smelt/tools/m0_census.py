#!/usr/bin/env python3
"""M0 selector census: read a reims-vgpu call recording (REIMS_VGPU_RECORD, metal2vulkan replay
stream format 2, metal2vulkan/docs/REPLAY-STREAM.md) and rank what the guest asked of Metal.

    m0_census.py DIR_OR_FIRST_SEGMENT [--blobs DIR] [--out REPORT.txt] [--json OUT.json]
                 [--since-frame N] [--until-frame N] [--top N]

DIR is the recording directory (every `<pid>.NNNN.m2vr` stream in it is read, each stream on its
own and then the sum), or the first segment of one stream. Blobs (metallibs) are read from
`--blobs` (default DIR/blobs) to count AIR intrinsics per library; their bytes are never copied.

Output: per selector counts (Metal's, then the host's own m2v.*), pixel formats with sizes and
usages, render pass shapes, render/compute pipeline states, vertex formats, samplers, depth/stencil
states, libraries by hash with their AIR intrinsics, and a table of which milestone of
METAL-DESIGN.md section 7 each used feature falls into.

GUEST DATA: recordings and blobs hold Apple's shaders and screen contents. Keep them on the Mac,
out of every repository. This script prints names, counts and hashes only.
"""
import argparse
import collections
import glob
import json
import os
import re
import struct
import sys

MAGIC = b"M2VRSTRM"

# MTLPixelFormat raw values (Metal headers; Apple-private ones the system UI uses included).
PIXEL_FORMATS = {
    0: "Invalid", 1: "A8Unorm", 10: "R8Unorm", 11: "R8Unorm_sRGB", 12: "R8Snorm", 13: "R8Uint",
    14: "R8Sint", 20: "R16Unorm", 22: "R16Snorm", 23: "R16Uint", 24: "R16Sint", 25: "R16Float",
    30: "RG8Unorm", 31: "RG8Unorm_sRGB", 32: "RG8Snorm", 33: "RG8Uint", 34: "RG8Sint",
    40: "B5G6R5Unorm", 41: "A1BGR5Unorm", 42: "ABGR4Unorm", 43: "BGR5A1Unorm",
    53: "R32Uint", 54: "R32Sint", 55: "R32Float", 60: "RG16Unorm", 62: "RG16Snorm",
    63: "RG16Uint", 64: "RG16Sint", 65: "RG16Float", 70: "RGBA8Unorm", 71: "RGBA8Unorm_sRGB",
    72: "RGBA8Snorm", 73: "RGBA8Uint", 74: "RGBA8Sint", 80: "BGRA8Unorm", 81: "BGRA8Unorm_sRGB",
    90: "RGB10A2Unorm", 91: "RGB10A2Uint", 92: "RG11B10Float", 93: "RGB9E5Float",
    94: "BGR10A2Unorm", 103: "RG32Uint", 104: "RG32Sint", 105: "RG32Float", 110: "RGBA16Unorm",
    112: "RGBA16Snorm", 113: "RGBA16Uint", 114: "RGBA16Sint", 115: "RGBA16Float",
    123: "RGBA32Uint", 124: "RGBA32Sint", 125: "RGBA32Float",
    130: "BC1_RGBA", 131: "BC1_RGBA_sRGB", 160: "PVRTC_RGB_2BPP", 162: "PVRTC_RGB_4BPP",
    164: "PVRTC_RGBA_2BPP", 166: "PVRTC_RGBA_4BPP", 170: "EAC_R11Unorm", 178: "EAC_RGBA8",
    180: "ETC2_RGB8", 181: "ETC2_RGB8_sRGB", 182: "ETC2_RGB8A1", 186: "ASTC_4x4_sRGB",
    204: "ASTC_4x4_LDR", 222: "ASTC_4x4_HDR", 240: "GBGR422", 241: "BGRG422",
    250: "Depth16Unorm", 252: "Depth32Float", 253: "Stencil8", 255: "Depth24Unorm_Stencil8",
    260: "Depth32Float_Stencil8", 261: "X32_Stencil8", 262: "X24_Stencil8",
    500: "BGRA10_XR", 501: "BGRA10_XR_sRGB", 552: "BGR10_XR", 553: "BGR10_XR_sRGB",
    # Apple-private formats (RGB10A8_2P_XR10, R10/RG10 packed, YCbCr) print as fmt<raw>:
    # their raw values were not checked offline.
}
LOAD = {0: "dontCare", 1: "load", 2: "clear"}
STORE = {0: "dontCare", 1: "store", 2: "resolve", 3: "storeResolve", 4: "unknown", 5: "custom"}
USAGE_BITS = {1: "read", 2: "write", 4: "renderTarget", 0x10: "pixelFormatView",
              0x20: "sparse?", 0x100: "atomic?"}
STORAGE = {0: "shared", 1: "managed", 2: "private", 3: "memoryless"}

# Feature -> the milestone of METAL-DESIGN.md section 7 that first needs it.
MILESTONE = [
    ("render pass clear/store, one colour", "M4"),
    ("vertex buffer / vertex descriptor", "M4"),
    ("textures sampled (BGRA8/RGBA8/R8)", "M6"),
    ("blit copy/fill", "M6"),
    ("compute dispatch", "M6"),
    ("blending", "M7"),
    ("scissor/viewport", "M7"),
    ("index buffers", "M7"),
    ("argument buffers / useResource", "M7"),
    ("shared events", "M7"),
    ("XR10 formats (BGR10_XR, RGB10A8_2P_XR10)", "M7"),
    ("MSAA / resolve", "M8"),
    ("memoryless attachments", "M8"),
    ("in-place colour reads [[color(n)]]", "M8"),
    ("depth/stencil", "M8"),
    ("mipmap generation", "M8"),
    ("imageblocks / tile dispatch", "M10"),
    ("threadgroup memory / barriers in compute", "M10"),
]


class Reader:
    def __init__(self, data, pos=0):
        self.d = data
        self.p = pos

    def u8(self):
        v = self.d[self.p]
        self.p += 1
        return v

    def varint(self):
        r = s = 0
        while True:
            b = self.d[self.p]
            self.p += 1
            r |= (b & 0x7F) << s
            if b < 0x80:
                return r
            s += 7

    def value(self, names):
        t = self.u8()
        if t == 0:
            return None
        if t in (1, 2):
            return t == 2
        if t == 3:
            return self.varint()
        if t == 4:
            z = self.varint()
            return (z >> 1) ^ -(z & 1)
        if t == 5:
            v = struct.unpack_from("<f", self.d, self.p)[0]
            self.p += 4
            return v
        if t == 6:
            v = struct.unpack_from("<d", self.d, self.p)[0]
            self.p += 8
            return v
        if t == 7:
            return ("obj", self.varint())
        if t == 8:
            return ("addr", self.varint())
        if t == 9:
            n = self.varint()
            s = bytes(self.d[self.p:self.p + n]).decode("utf-8", "replace")
            self.p += n
            return s
        if t == 10:
            n = self.varint()
            self.p += n
            return ("bytes", n)
        if t == 11:
            h = bytes(self.d[self.p:self.p + 32]).hex()
            self.p += 32
            return ("blob", h)
        if t == 12:
            return [self.value(names) for _ in range(self.varint())]
        if t == 13:
            m = {}
            for _ in range(self.varint()):
                k = names.get(self.varint(), "?")
                m[k] = self.value(names)
            return m
        raise ValueError("unknown value tag %d at %d" % (t, self.p - 1))


def segments_of(path):
    """Streams in a directory (by stem) or the one stream whose first segment `path` is."""
    if os.path.isdir(path):
        stems = collections.defaultdict(list)
        for f in glob.glob(os.path.join(path, "*.m2vr")):
            m = re.match(r"(.*)\.(\d{4})\.m2vr$", f)
            stems[m.group(1) if m else f[:-5]].append(f)
        return {os.path.basename(k): sorted(v) for k, v in sorted(stems.items())}
    m = re.match(r"(.*)\.(\d{4})\.m2vr$", path)
    if m:
        return {os.path.basename(m.group(1)): sorted(glob.glob(m.group(1) + ".[0-9][0-9][0-9][0-9].m2vr"))}
    return {os.path.basename(path): [path]}


def records(files):
    """(kind, payload memoryview) for each whole record of the stream's segments, in order."""
    for f in files:
        with open(f, "rb") as fh:
            data = memoryview(fh.read())
        if bytes(data[:8]) != MAGIC:
            raise ValueError("%s: not a replay stream" % f)
        r = Reader(data, 16)
        while r.p < len(data):
            start = r.p
            try:
                kind = r.u8()
                n = r.varint()
            except IndexError:
                sys.stderr.write("%s: record cut short at %d\n" % (f, start))
                break
            if r.p + n > len(data):
                sys.stderr.write("%s: record cut short at %d\n" % (f, start))
                break
            yield kind, data[r.p:r.p + n]
            r.p += n


def fmt_name(v):
    if isinstance(v, int):
        return PIXEL_FORMATS.get(v, "fmt%d" % v)
    return str(v)


def usage_name(v):
    if not isinstance(v, int):
        return str(v)
    return "|".join(n for b, n in USAGE_BITS.items() if v & b) or "unknown(0)"


def obj(v):
    return v[1] if isinstance(v, tuple) and v and v[0] == "obj" else None


class Census:
    def __init__(self, since_frame=None, until_frame=None):
        self.sel = collections.Counter()
        self.sel_by_recv = collections.Counter()
        self.kind_of = {}          # object id -> selector that made it
        self.tex_desc = {}         # descriptor object -> map
        self.tex_info = {}         # texture object -> (format, w, h, usage, storage, samples)
        self.pass_desc = {}        # pass descriptor object -> state
        self.textures = collections.Counter()
        self.formats = collections.Counter()
        self.passes = collections.Counter()
        self.rpso = collections.Counter()
        self.cpso = collections.Counter()
        self.vertex_formats = collections.Counter()
        self.samplers = collections.Counter()
        self.depth_stencil = collections.Counter()
        self.libraries = collections.Counter()
        self.lib_of = {}
        self.fn_name = {}
        self.pso_key = {}
        self.pso_uses = collections.Counter()
        self.functions = collections.Counter()
        self.features = collections.Counter()
        self.frames = 0
        self.since = since_frame
        self.until = until_frame
        self.write_bytes = 0
        self.calls = 0

    def merge(self, o):
        """Adds another stream's counts (its objects stay its own)."""
        for k, v in vars(o).items():
            if isinstance(v, collections.Counter):
                getattr(self, k).update(v)
        self.frames += o.frames
        self.calls += o.calls
        self.write_bytes += o.write_bytes

    def in_range(self):
        if self.since is not None and self.frames < self.since:
            return False
        if self.until is not None and self.frames > self.until:
            return False
        return True

    def feed(self, files):
        names = {}
        n = 0
        for kind, p in records(files):
            if kind == 1:
                n += 1
                names[n] = bytes(p).decode("utf-8", "replace")
            elif kind == 2:
                pass  # blob: the bytes stay in the stream; the blobs directory holds them too
            elif kind == 3:
                r = Reader(p)
                sel = names.get(r.varint(), "?")
                if sel == "m2v.write":
                    self.write_bytes += len(p)
                    if self.in_range():
                        self.sel[sel] += 1
                    continue
                recv = r.varint()
                result = r.varint()
                args = [r.value(names) for _ in range(r.varint())]
                answers = {}
                for _ in range(r.varint()):
                    k = names.get(r.varint(), "?")
                    answers[k] = r.value(names)
                self.call(sel, recv, result, args, answers)
            else:
                raise ValueError("unknown record kind %d" % kind)

    def call(self, sel, recv, result, args, answers):
        self.calls += 1
        if result:
            self.kind_of[result] = sel
        # Descriptor state is tracked through the whole stream, counts only in range.
        if sel == "m2v.textureDescriptor" and args and isinstance(args[0], dict):
            self.tex_desc[result] = dict(args[0])
        elif sel.startswith("MTLTextureDescriptor.texture2DDescriptorWithPixelFormat"):
            self.tex_desc[result] = {"pixelFormat": args[0], "width": args[1], "height": args[2],
                                     "usage": 1, "textureType": 2}
        elif sel in ("setUsage:", "setResourceOptions:") and recv in self.tex_desc and args:
            self.tex_desc[recv]["usage" if sel == "setUsage:" else "resourceOptions"] = args[0]
        elif sel == "MTLRenderPassDescriptor.new" or sel == "MTLRenderPassDescriptor.renderPassDescriptor":
            self.pass_desc[result] = {"pass": {}, "colors": {}, "depth": None, "stencil": None}
        elif sel == "m2v.setPass" and recv in self.pass_desc and args:
            self.pass_desc[recv]["pass"].update({k: v for k, v in args[0].items() if v is not None})
        elif sel == "m2v.setColorAttachment" and recv in self.pass_desc and len(args) == 2:
            cur = self.pass_desc[recv]["colors"].setdefault(args[0], {})
            cur.update({k: v for k, v in (args[1] or {}).items() if v is not None})
        elif sel in ("m2v.setDepthAttachment", "m2v.setStencilAttachment") and recv in self.pass_desc and args:
            key = "depth" if "Depth" in sel else "stencil"
            cur = self.pass_desc[recv][key] or {}
            cur.update({k: v for k, v in (args[0] or {}).items() if v is not None})
            self.pass_desc[recv][key] = cur
        elif sel == "m2v.present":
            self.frames += 1

        if sel.startswith("newTexture") or sel.startswith("newLinearTexture") or sel.startswith("newTiledTexture"):
            d = args[0] if args and isinstance(args[0], dict) else self.tex_desc.get(obj(args[0]) if args else None)
            if d:
                opt = d.get("resourceOptions")
                storage = d.get("storageMode")
                if storage is None and isinstance(opt, int):
                    storage = (opt >> 4) & 0xF
                info = (fmt_name(d.get("pixelFormat")), d.get("width"), d.get("height"),
                        usage_name(d.get("usage")), STORAGE.get(storage, storage),
                        d.get("sampleCount") or 1)
                if result:
                    self.tex_info[result] = info
                if self.in_range():
                    how = "drawable" if answers.get("m2v.drawable") else sel.split(":")[0]
                    self.textures[(how,) + info] += 1
                    self.formats[info[0]] += 1
        elif sel.startswith("newTextureView") and args and recv in self.tex_info and result:
            base = self.tex_info[recv]
            self.tex_info[result] = (fmt_name(args[0]),) + base[1:]

        # Names of libraries, functions and pipeline states, whole stream (ids are never reused).
        if sel == "newLibraryWithData:error:" and args and isinstance(args[0], tuple) and result:
            self.lib_of[result] = args[0][1][:12]
        elif sel.startswith("newFunctionWithName") and args and result:
            self.fn_name[result] = "%s@%s" % (args[0], self.lib_of.get(recv, "?"))
        elif sel in ("setRenderPipelineState:", "setComputePipelineState:") and args and self.in_range():
            key = self.pso_key.get(obj(args[0]))
            if key:
                self.pso_uses[key] += 1

        if not self.in_range():
            if sel.startswith("newRenderPipelineState") and args and isinstance(args[0], dict) and result:
                self.pso_key[result] = self.render_pipeline(args[0], count=False)
            elif sel.startswith("newComputePipelineState") and args and result:
                self.pso_key[result] = self.compute_pipeline(args[0], count=False)
            return
        self.sel[sel] += 1
        rk = self.kind_of.get(recv)
        if rk:
            self.sel_by_recv[(rk, sel)] += 1

        if sel == "renderCommandEncoderWithDescriptor:" and args:
            d = self.pass_desc.get(obj(args[0]))
            if d:
                self.passes[self.pass_shape(d)] += 1
        elif sel.startswith("newRenderPipelineState") and args and isinstance(args[0], dict):
            k = self.render_pipeline(args[0])
            if result:
                self.pso_key[result] = k
        elif sel.startswith("newComputePipelineState") and args:
            k = self.compute_pipeline(args[0])
            if result:
                self.pso_key[result] = k
        elif sel == "newSamplerStateWithDescriptor:" and args and isinstance(args[0], dict):
            d = args[0]
            self.samplers[tuple((k, d.get(k)) for k in (
                "minFilter", "magFilter", "mipFilter", "sAddressMode", "tAddressMode",
                "maxAnisotropy", "compareFunction", "normalizedCoordinates", "supportArgumentBuffers"))] += 1
        elif sel == "newDepthStencilStateWithDescriptor:" and args and isinstance(args[0], dict):
            d = args[0]
            self.depth_stencil[(d.get("depthCompareFunction"), d.get("depthWriteEnabled"),
                                bool(d.get("front")), bool(d.get("back")))] += 1
            self.features["depth/stencil"] += 1
        elif sel == "newLibraryWithData:error:" and args:
            v = args[0]
            self.libraries[v[1] if isinstance(v, tuple) else str(v)] += 1
        elif sel.startswith("newFunctionWithName") and args:
            self.functions[str(args[0])] += 1
        self.feature_of_call(sel, args)

    def pass_shape(self, d):
        cols = []
        for i in sorted(d["colors"]):
            a = d["colors"][i]
            t = obj(a.get("texture"))
            if not t:
                continue
            info = self.tex_info.get(t, ("?", "?", "?", "?", "?", 1))
            res = "+resolve" if obj(a.get("resolveTexture")) else ""
            cols.append("c%d:%s/%s/%s/%s/x%s%s" % (i, info[0], info[4], LOAD.get(a.get("loadAction"), a.get("loadAction")),
                                                 STORE.get(a.get("storeAction"), a.get("storeAction")), info[5], res))
            if info[5] and info[5] != 1:
                self.features["MSAA / resolve"] += 1
            if info[4] == "memoryless":
                self.features["memoryless attachments"] += 1
            if "XR" in str(info[0]):
                self.features["XR10 formats (BGR10_XR, RGB10A8_2P_XR10)"] += 1
        for key in ("depth", "stencil"):
            a = d[key]
            if a and obj(a.get("texture")):
                info = self.tex_info.get(obj(a["texture"]), ("?",) * 5 + (1,))
                cols.append("%s:%s/%s/%s" % (key, info[0], LOAD.get(a.get("loadAction"), a.get("loadAction")),
                                             STORE.get(a.get("storeAction"), a.get("storeAction"))))
                self.features["depth/stencil"] += 1
        p = d["pass"]
        extra = []
        for k in ("imageblockSampleLength", "tileWidth", "tileHeight", "threadgroupMemoryLength",
                  "rasterizationRateMap", "visibilityResultBuffer"):
            if p.get(k) not in (None, 0, ("obj", 0)):
                extra.append(k)
                if k in ("imageblockSampleLength", "tileWidth", "threadgroupMemoryLength"):
                    self.features["imageblocks / tile dispatch"] += 1
        self.features["render pass clear/store, one colour"] += 1
        return " ".join(cols) + ((" [" + ",".join(extra) + "]") if extra else "")

    def fn(self, v):
        o = obj(v)
        return self.fn_name.get(o, "fn#%s" % o) if o else str(v)

    def compute_pipeline(self, d, count=True):
        d = d if isinstance(d, dict) else {}
        k = ("compute", self.fn(d.get("function")), str(d.get("maxTotalThreadsPerThreadgroup")),
             "stageInput" if d.get("stageInput") else "-")
        if count:
            self.cpso[k] += 1
        return k

    def render_pipeline(self, d, count=True):
        if not count:
            saved = (self.features.copy(), self.vertex_formats.copy())
        colors = []
        for item in d.get("colors") or []:
            if isinstance(item, list) and len(item) == 2 and isinstance(item[1], dict):
                c = item[1]
                colors.append("c%s:%s%s" % (item[0], fmt_name(c.get("pixelFormat")),
                                           "+blend(%s,%s,%s)" % (c.get("sourceRgbBlendFactor"), c.get("destinationRgbBlendFactor"),
                                                                c.get("rgbBlendOperation")) if c.get("blendingEnabled") else ""))
                if c.get("blendingEnabled"):
                    self.features["blending"] += 1
        vd = d.get("vertexDescriptor")
        vfmts = []
        if isinstance(vd, dict):
            for a in vd.get("attributes") or []:
                if isinstance(a, dict) and a.get("format"):
                    vfmts.append(str(a.get("format")))
                    self.vertex_formats[a.get("format")] += 1
            if vfmts:
                self.features["vertex buffer / vertex descriptor"] += 1
        k = ("render", self.fn(d.get("vertex")), self.fn(d.get("fragment")), " ".join(colors),
             fmt_name(d.get("depthPixelFormat")) if d.get("depthPixelFormat") else "-",
             str(d.get("rasterSampleCount") or 1), ",".join(vfmts) or "-")
        if count:
            self.rpso[k] += 1
        else:
            self.features, self.vertex_formats = saved
        return k

    def feature_of_call(self, sel, args):
        s = sel
        if s.startswith("drawIndexed") or "IndexBuffer" in s:
            self.features["index buffers"] += 1
        if s.startswith("setScissorRect") or s.startswith("setViewport"):
            self.features["scissor/viewport"] += 1
        if s.startswith("copyFrom") or s.startswith("fillBuffer"):
            self.features["blit copy/fill"] += 1
        if s.startswith("generateMipmaps"):
            self.features["mipmap generation"] += 1
        if s.startswith("dispatchThreads") or s.startswith("dispatchThreadgroups"):
            self.features["compute dispatch"] += 1
        if s.startswith("dispatchThreadsPerTile") or s.startswith("setImageblock") or s.startswith("setTile"):
            self.features["imageblocks / tile dispatch"] += 1
        if s.startswith("setThreadgroupMemoryLength") or s.startswith("memoryBarrier"):
            self.features["threadgroup memory / barriers in compute"] += 1
        if s.startswith("useResource") or s.startswith("useHeap") or s.startswith("newArgumentEncoder"):
            self.features["argument buffers / useResource"] += 1
        if s.startswith("setFragmentTexture") or s.startswith("setFragmentSamplerState"):
            self.features["textures sampled (BGRA8/RGBA8/R8)"] += 1
        if s in ("newSharedEvent", "encodeSignalEvent:value:", "encodeWaitForEvent:value:"):
            self.features["shared events"] += 1


AIR_RE = re.compile(rb"air\.[a-z_][a-z0-9_.]{2,60}")
# Only names that mean the feature by themselves. `air.render_target` tags colour outputs and
# [[color(n)]] inputs alike (metal2vulkan-air abi/mod.rs:727), so in-place reads cannot be told from
# a string scan: that row stays "not seen" here and needs the AIR reader (M0-NOTES.md, gaps).
FEATURE_INTRINSICS = [
    ("imageblocks / tile dispatch", re.compile(r"air\.(imageblock|get_imageblock)")),
    ("threadgroup memory / barriers in compute", re.compile(r"air\.wg\.barrier")),
]


def blob_intrinsics(blobs_dir, hashes):
    """For each library hash, the set of air.* names its bytes hold (a string scan of the
    bitcode's symbol and metadata strings: an approximation, no disassembly)."""
    out = {}
    for h in hashes:
        f = os.path.join(blobs_dir, h)
        if not os.path.exists(f):
            continue
        with open(f, "rb") as fh:
            data = fh.read()
        names = set()
        for m in AIR_RE.finditer(data):
            n = m.group(0).decode()
            names.add(re.sub(r"\.(v\d+)?[fiu](8|16|32|64)$|\.p\d.*$", "", n))
        out[h] = names
    return out


CALLS_RE = re.compile(r"calls: (.+?): (\d+) in [\d.]+ s, [\d.]+ ms here;(.*)$")


def host_log_by_client(path, out):
    """gpu-host -v's `calls:` lines summed per client (gpu-host.cpp note_call): the one per-process
    view there is. Calls are accelerator calls by op/selector; `submits by type` are the wire
    messages that still come one a call (not the rings' commands), by RGFX_CMD number."""
    calls = collections.Counter()
    by_op = collections.defaultdict(collections.Counter)
    submits = collections.defaultdict(collections.Counter)
    with open(path, errors="replace") as fh:
        for line in fh:
            mm = CALLS_RE.search(line)
            if not mm:
                continue
            client, n, rest = mm.group(1), int(mm.group(2)), mm.group(3)
            calls[client] += n
            head, _, sub = rest.partition("; submits by type")
            for op, cnt in re.findall(r" (\d+/0x[0-9a-f]+):(\d+)x", head.split("asleep")[0]):
                by_op[client][op] += int(cnt)
            for t, cnt in re.findall(r" (\d+):(\d+)", sub.split(";")[0]):
                submits[client]["0x%x" % int(t)] += int(cnt)
    out.write("=== gpu-host -v calls per client (%s) ===\n" % path)
    for client, n in calls.most_common():
        out.write("%10d  %s\n" % (n, client))
        out.write("            ops: %s\n" % " ".join("%s:%d" % kv for kv in by_op[client].most_common(12)))
        if submits[client]:
            out.write("            submits: %s\n" % " ".join("%s:%d" % kv for kv in submits[client].most_common(12)))
    out.write("\n")


def top(counter, n):
    return counter.most_common(n)


def report(name, c, blobs_dir, n, out):
    w = out.write
    w("=== %s: %d calls, %d frames (m2v.present), m2v.write payload %.1f MB ===\n" % (
        name, c.calls, c.frames, c.write_bytes / 1e6))
    metal = collections.Counter({k: v for k, v in c.sel.items() if not k.startswith("m2v.")})
    host = collections.Counter({k: v for k, v in c.sel.items() if k.startswith("m2v.")})
    w("\n-- Metal selectors (%d distinct), most first --\n" % len(metal))
    for k, v in metal.most_common():
        w("%10d  %s\n" % (v, k))
    w("\n-- host's own m2v.* records --\n")
    for k, v in host.most_common():
        w("%10d  %s\n" % (v, k))
    w("\n-- selector by receiver kind (made by), top %d --\n" % n)
    for (rk, s), v in top(c.sel_by_recv, n):
        w("%10d  %-45s %s\n" % (v, rk, s))
    w("\n-- pixel formats of textures made --\n")
    for k, v in c.formats.most_common():
        w("%10d  %s\n" % (v, k))
    w("\n-- textures: how, format, width, height, usage, storage, samples (top %d) --\n" % n)
    for k, v in top(c.textures, n):
        w("%10d  %s\n" % (v, " ".join(str(x) for x in k)))
    w("\n-- render pass shapes (slot:format/storage/load/store/xsamples) (top %d of %d) --\n" % (n, len(c.passes)))
    for k, v in top(c.passes, n):
        w("%10d  %s\n" % (v, k))
    w("\n-- render pipeline states: vertex, fragment, colours, depth, samples, vertex formats (top %d of %d) --\n" % (n, len(c.rpso)))
    for k, v in top(c.rpso, n):
        w("%10d  %s\n" % (v, " | ".join(k)))
    w("\n-- pipeline states ranked by set...PipelineState: binds (top %d) --\n" % n)
    for k, v in top(c.pso_uses, n):
        w("%10d  %s\n" % (v, " | ".join(k)))
    w("\n-- compute pipeline states (top %d of %d) --\n" % (n, len(c.cpso)))
    for k, v in top(c.cpso, n):
        w("%10d  %s\n" % (v, " | ".join(k)))
    w("\n-- vertex attribute formats (MTLVertexFormat raw) --\n")
    for k, v in c.vertex_formats.most_common():
        w("%10d  %s\n" % (v, k))
    w("\n-- sampler states --\n")
    for k, v in c.samplers.most_common():
        w("%10d  %s\n" % (v, " ".join("%s=%s" % kv for kv in k)))
    w("\n-- depth/stencil states (compare, write, front, back) --\n")
    for k, v in c.depth_stencil.most_common():
        w("%10d  %s\n" % (v, k))
    w("\n-- functions made, top %d of %d --\n" % (n, len(c.functions)))
    for k, v in top(c.functions, n):
        w("%10d  %s\n" % (v, k))
    intr = blob_intrinsics(blobs_dir, c.libraries) if blobs_dir else {}
    w("\n-- libraries (newLibraryWithData:) by SHA-256: %d distinct, %d with blobs on disk --\n" % (
        len(c.libraries), len(intr)))
    use = collections.Counter()
    for h, v in c.libraries.most_common():
        w("%10d  %s  %d air.* names\n" % (v, h, len(intr.get(h, ()))))
        for name in intr.get(h, ()):
            use[name] += 1
    if use:
        w("\n-- AIR intrinsics: libraries using each --\n")
        for k, v in use.most_common():
            w("%10d  %s\n" % (v, k))
    for feat, rx in FEATURE_INTRINSICS:
        if any(rx.match(k) for k in use):
            c.features[feat] += sum(v for k, v in use.items() if rx.match(k))
    w("\n-- features against METAL-DESIGN.md milestones --\n")
    for feat, ms in MILESTONE:
        n_ = c.features.get(feat, 0)
        w("%-4s %-45s %s\n" % (ms, feat, ("used (%d)" % n_) if n_ else "not seen"))
    w("\n")


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("path")
    ap.add_argument("--blobs")
    ap.add_argument("--out")
    ap.add_argument("--json")
    ap.add_argument("--since-frame", type=int)
    ap.add_argument("--until-frame", type=int)
    ap.add_argument("--top", type=int, default=40)
    ap.add_argument("--host-log", help="gpu-host.log: also sum its per-client `calls:` lines")
    a = ap.parse_args()
    blobs = a.blobs or (os.path.join(a.path, "blobs") if os.path.isdir(a.path) else
                        os.path.join(os.path.dirname(a.path), "blobs"))
    if not os.path.isdir(blobs):
        blobs = None
    out = open(a.out, "w") if a.out else sys.stdout
    if a.host_log:
        host_log_by_client(a.host_log, out)
    streams = segments_of(a.path)
    if not streams:
        sys.exit("no .m2vr stream under %s" % a.path)
    total = Census(a.since_frame, a.until_frame)
    every = {}
    for stem, files in streams.items():
        c = Census(a.since_frame, a.until_frame)
        c.feed(files)
        report(stem, c, blobs, a.top, out)
        every[stem] = c
        if len(streams) > 1:
            total.merge(c)
    if len(streams) > 1:
        report("all streams", total, blobs, a.top, out)
    if a.json:
        best = total if len(streams) > 1 else next(iter(every.values()))
        with open(a.json, "w") as fh:
            json.dump({"selectors": best.sel, "formats": best.formats,
                       "passes": best.passes.most_common(), "features": best.features,
                       "libraries": best.libraries}, fh, indent=1, default=str)


if __name__ == "__main__":
    main()
