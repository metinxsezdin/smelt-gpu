"""Prints the groups of vendor-compiled chain shaders dumped by gen5.py (dir/vend/*.bin); * marks groups not in the common body."""
import sys, struct, glob, os; from asm import *; from ana4 import groups, hexg
def prog(f):
    b = open(f, "rb").read(); q = 0
    while q + 16 <= len(b):
        a, s = struct.unpack_from("<QQ", b, q); m = b[q + 16:q + 16 + s]; q += 16 + s
        if s == 16384 and m[0x3280:0x3284] == HEAD[:4]:
            c = m[0x3280:0x3500]; e = 0
            while any(c[e:e + 16]): e += 4
            return c[:e]
if __name__ == "__main__":
    body = {hexg(g) for g in groups(code("sub_3_4"))[0]} - {"404c9210 20009001 980a2c84"}
    for f in sys.argv[2:] or sorted(glob.glob(sys.argv[1] + "/vend/*.bin")):
        c = prog(f); print("==", os.path.basename(f), open(f[:-4] + ".comp").read().split("uint t=")[1].split(";")[0] if os.path.exists(f[:-4] + ".comp") else "")
        if c is None: print("   not found"); continue
        for g in groups(c)[0]:
            if hexg(g) not in body: print("    ", hexg(g))
