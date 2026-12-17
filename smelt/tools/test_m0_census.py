#!/usr/bin/env python3
"""Tests of m0_census.py on a stream written here by the format's rules (REPLAY-STREAM.md 1-3, 9):
no guest data. Run: python3 -m unittest smelt/tools/test_m0_census.py"""
import io
import os
import struct
import sys
import tempfile
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import m0_census as m  # noqa: E402


def varint(n):
    out = bytearray()
    while True:
        b = n & 0x7F
        n >>= 7
        if n:
            out.append(b | 0x80)
        else:
            out.append(b)
            return bytes(out)


class Writer:
    def __init__(self):
        self.out = bytearray(b"M2VRSTRM" + struct.pack("<II", 2, 3))
        self.names = {}

    def rec(self, kind, payload):
        self.out += bytes([kind]) + varint(len(payload)) + payload

    def name(self, s):
        if s not in self.names:
            self.names[s] = len(self.names) + 1
            self.rec(1, s.encode())
        return self.names[s]

    def val(self, v):
        if v is None:
            return b"\0"
        if v is True or v is False:
            return bytes([2 if v else 1])
        if isinstance(v, int):
            return b"\3" + varint(v)
        if isinstance(v, str):
            return b"\x09" + varint(len(v)) + v.encode()
        if isinstance(v, tuple) and v[0] == "obj":
            return b"\7" + varint(v[1])
        if isinstance(v, tuple) and v[0] == "blob":
            return b"\x0b" + bytes.fromhex(v[1])
        if isinstance(v, tuple) and v[0] == "bytes":
            return b"\x0a" + varint(len(v[1])) + v[1]
        if isinstance(v, list):
            return b"\x0c" + varint(len(v)) + b"".join(self.val(x) for x in v)
        if isinstance(v, dict):
            ids = [(self.name(k), x) for k, x in v.items()]
            return b"\x0d" + varint(len(ids)) + b"".join(varint(i) + self.val(x) for i, x in ids)
        raise TypeError(v)

    def call(self, sel, recv=0, result=0, args=(), answers=None):
        s = self.name(sel)
        body_args = b"".join(self.val(a) for a in args)
        ans = answers or {}
        ans_ids = [(self.name(k), x) for k, x in ans.items()]
        p = varint(s) + varint(recv) + varint(result) + varint(len(args)) + body_args
        p += varint(len(ans_ids)) + b"".join(varint(i) + self.val(x) for i, x in ans_ids)
        self.rec(3, p)


def sample_stream(path, blobs):
    w = Writer()
    O = lambda i: ("obj", i)  # noqa: E731
    w.call("MTLCreateSystemDefaultDevice", 0, 1)
    w.call("m2v.deviceIdentity", 1, 0, (), {"name": "test", "hasUnifiedMemory": True})
    w.call("newCommandQueue", 1, 2)
    w.call("m2v.textureDescriptor", 0, 10, [{"textureType": 2, "pixelFormat": 80, "width": 1170,
                                               "height": 2532, "usage": 5, "resourceOptions": 0x20}])
    w.call("newTextureWithDescriptor:", 1, 11, [O(10)])
    w.call("m2v.textureDescriptor", 0, 12, [{"pixelFormat": 552, "width": 64, "height": 64,
                                               "usage": 4, "resourceOptions": 0x30, "sampleCount": 4}])
    w.call("newTextureWithDescriptor:", 1, 13, [O(12)])
    lib = "ab" * 32
    with open(os.path.join(blobs, lib), "wb") as f:
        f.write(b"\0BC\xc0\xde air.sample_texture_2d.v4f32 air.color air.imageblock_data junk")
    w.rec(2, bytes.fromhex(lib) + b"metallib")
    w.call("newLibraryWithData:error:", 1, 20, [("blob", lib)])
    w.call("newFunctionWithName:", 20, 21, ["vs"])
    w.call("newFunctionWithName:", 20, 22, ["fs"])
    w.call("newRenderPipelineStateWithDescriptor:error:", 1, 23, [{
        "vertex": O(21), "fragment": O(22),
        "colors": [[0, {"pixelFormat": 80, "blendingEnabled": True, "sourceRgbBlendFactor": 1,
                        "destinationRgbBlendFactor": 5, "rgbBlendOperation": 0}]],
        "vertexDescriptor": {"layouts": [{"bufferIndex": 0, "stride": 16}],
                             "attributes": [{"attributeIndex": 0, "format": 29, "offset": 0, "bufferIndex": 0}]},
        "rasterSampleCount": 1}])
    w.call("newSamplerStateWithDescriptor:", 1, 24, [{"minFilter": 1, "magFilter": 1, "sAddressMode": 0}])
    for frame in range(3):
        w.call("commandBuffer", 2, 30 + frame * 10)
        w.call("MTLRenderPassDescriptor.new", 0, 31 + frame * 10)
        w.call("m2v.setColorAttachment", 31 + frame * 10, 0, [0, {"texture": O(11), "loadAction": 2, "storeAction": 1}])
        w.call("m2v.setColorAttachment", 31 + frame * 10, 0, [1, {"texture": O(13), "loadAction": 0, "storeAction": 0}])
        w.call("renderCommandEncoderWithDescriptor:", 30 + frame * 10, 32 + frame * 10, [O(31 + frame * 10)])
        w.call("setRenderPipelineState:", 32 + frame * 10, 0, [O(23)])
        w.call("setScissorRect:", 32 + frame * 10, 0, [{"x": 0, "y": 0, "width": 10, "height": 10}])
        w.call("drawPrimitives:vertexStart:vertexCount:", 32 + frame * 10, 0, [3, 0, 4])
        w.call("endEncoding", 32 + frame * 10)
        w.call("m2v.write", 11, 0, [[0, ("bytes", b"x" * 100)]])
        w.call("commit", 30 + frame * 10)
        w.call("m2v.present", 1, 0, [O(11)])
    # A cut-short last record: the reader must stop there, keeping everything before.
    w.out += b"\x03\x50\x01"
    with open(path, "wb") as f:
        f.write(w.out)


class CensusTest(unittest.TestCase):
    def setUp(self):
        self.dir = tempfile.mkdtemp()
        os.mkdir(os.path.join(self.dir, "blobs"))
        sample_stream(os.path.join(self.dir, "1234.0000.m2vr"), os.path.join(self.dir, "blobs"))

    def census(self, **kw):
        c = m.Census(kw.get("since"), kw.get("until"))
        c.feed(m.segments_of(self.dir)["1234"])
        return c

    def test_selector_counts(self):
        c = self.census()
        self.assertEqual(c.sel["drawPrimitives:vertexStart:vertexCount:"], 3)
        self.assertEqual(c.sel["m2v.write"], 3)
        self.assertEqual(c.frames, 3)
        self.assertEqual(c.sel_by_recv[("renderCommandEncoderWithDescriptor:", "endEncoding")], 3)

    def test_textures_and_formats(self):
        c = self.census()
        self.assertEqual(c.formats["BGRA8Unorm"], 1)
        self.assertEqual(c.formats["BGR10_XR"], 1)
        self.assertIn(("newTextureWithDescriptor", "BGR10_XR", 64, 64, "renderTarget", "memoryless", 4), c.textures)

    def test_pass_shape(self):
        c = self.census()
        (shape, n), = c.passes.items()
        self.assertEqual(n, 3)
        self.assertEqual(shape, "c0:BGRA8Unorm/private/clear/store/x1 c1:BGR10_XR/memoryless/dontCare/dontCare/x4")
        self.assertGreater(c.features["MSAA / resolve"], 0)
        self.assertGreater(c.features["memoryless attachments"], 0)

    def test_pipeline_vertex_sampler(self):
        c = self.census()
        self.assertEqual(c.vertex_formats[29], 1)
        (k, _), = c.rpso.items()
        self.assertIn("+blend(1,5,0)", k[3])
        self.assertEqual(len(c.samplers), 1)
        self.assertEqual(c.functions["vs"], 1)

    def test_pipelines_named_and_ranked_by_binds(self):
        c = self.census()
        (k, n), = c.pso_uses.items()
        self.assertEqual(n, 3)
        self.assertEqual(k[1:3], ("vs@" + "ab" * 6, "fs@" + "ab" * 6))

    def test_frame_window_keeps_names(self):
        c = self.census(since=1)
        (k, n), = c.pso_uses.items()
        self.assertEqual(n, 2)
        self.assertEqual(k[1], "vs@" + "ab" * 6)
        self.assertEqual(len(c.rpso), 0)

    def test_merge_sums_streams(self):
        a, b = self.census(), self.census()
        t = m.Census()
        t.merge(a)
        t.merge(b)
        self.assertEqual(t.sel["drawPrimitives:vertexStart:vertexCount:"], 6)
        self.assertEqual(t.frames, 6)

    def test_host_log_calls_per_client(self):
        log = os.path.join(self.dir, "gpu-host.log")
        with open(log, "w") as f:
            for _ in range(2):
                f.write("gpu-host: calls: 812 SpringBoard: 120 in 1.00 s, 3.2 ms here; 4/0x101:100x2.0ms"
                        " 4/0x102:20x1.2ms; submits by type 524:3; asleep for completions: 4/0x107:5x990.0ms\n")
        buf = io.StringIO()
        m.host_log_by_client(log, buf)
        text = buf.getvalue()
        self.assertIn("       240  812 SpringBoard", text)
        self.assertIn("4/0x101:200", text)
        self.assertIn("0x20c:6", text)
        self.assertNotIn("0x107", text)

    def test_frame_range(self):
        c = self.census(since=1)
        self.assertEqual(c.sel["drawPrimitives:vertexStart:vertexCount:"], 2)

    def test_report_and_intrinsics(self):
        c = self.census()
        buf = io.StringIO()
        m.report("t", c, os.path.join(self.dir, "blobs"), 10, buf)
        text = buf.getvalue()
        self.assertIn("air.sample_texture_2d", text)
        # air.color / air.render_target alone say nothing of in-place reads.
        self.assertRegex(text, r"M8\s+in-place colour reads \[\[color\(n\)\]\]\s+not seen")
        self.assertRegex(text, r"M10\s+imageblocks / tile dispatch\s+used")
        self.assertRegex(text, r"M8\s+mipmap generation\s+not seen")


if __name__ == "__main__":
    unittest.main()
