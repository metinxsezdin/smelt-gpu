"""Fragment sample group (`..3e`): forms and the few fields that vary (pvr/SAMPLE-NOTES.md). Vendor words are read from the
cap20 fit dumps at run time (scratchpad), never stored here.
  python3 sample.py table [SP]    the form table: (form) -> sample group words, from SP/cap20/fit
  python3 sample.py decode FILE   sample groups of one va dump, with the decoded fields
  python3 sample.py freeze [SP]   blind predictions (form rule, fit dumps only) -> SP/cap20/frozen.json + sha256
  python3 sample.py blind  [SP]   score the blind runs ONCE (refuses if SP/cap20/blind_score.txt exists)
Fields [fit, cap20]: word 0 bits 11 + 14 set on a sample of the SECOND texture (binding 1), clear for binding 0;
word 1 bit 15 set on the second sample of a program (TEXTURE-NOTES S2); word 1 bit 25 clear = bias, set = explicit LOD
(textureLod) / none; 3 words iff textureOffset (word 2 = 800c8100). Coordinate and result registers are NOT fields
the vendor varies: which varying (location, components) and which texture binding are selected in the PDS (DOUTI /
descriptor DMA), and computed coordinates always sit in the same temps, so the group is chosen by form only."""
import hashlib, json, os, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import flow as F  # noqa: E402

SPD = "/private/tmp/claude-501/-Users-ecemnurerdem-idroid-pixel10-handover/cf5b4eb4-a271-5f19-9395-1b0e6aa8c7ec/scratchpad"
def samples(p):
    out = []
    for a, g in F.fsegs(p):
        out += ["%s" % " ".join("%08x" % w for w in x) for x in g if x[0] & 0x7f == 0x3e]
    return out
# form -> the fit run that defines it (one change from the base each)
FORM = {"vary": "c_var", "tmp": "c_tmp", "uni": "c_uni", "const": "c_const", "fc": "c_fc", "r": "ch_r", "g": "ch_g",
        "a": "ch_a", "rg": "ch_rg", "ba": "ch_ba", "rgb": "ch_rgb", "two": "two_mix", "two_tex": "t2_shared",
        "mulv": "mul_var", "mulu": "mul_uni", "sat": "sat_tex", "bias": "bias", "lod": "lod", "off": "off"}
def table(sp): return {f: samples(f"{sp}/cap20/fit/out/{r}.va.ta3d") for f, r in FORM.items()}
def fields(w):
    ws = [int(x, 16) for x in w.split()]
    return dict(words=len(ws), tex2=int(ws[0] >> 11 & 1 and ws[0] >> 14 & 1), second=(ws[1] >> 15 & 1) if len(ws) > 1 else None,
                lod=(ws[1] >> 25 & 1) if len(ws) > 1 else None, offset=len(ws) == 3)
# blind rule (written before reading any blind dump): the form of the change that touches the sample group the most
BLIND_FORM = {"B_zw_rg": "rg", "B_uni_r": "uni", "B_tmp_mulu": "tmp", "B_t2_b": "ba", "B_bias_tmp": "bias", "B_off_zw": "off",
              "B_sat_yx": "sat", "B_mix_rev": "two", "B_lod_ba": "lod", "B_fc_rgb": "fc", "B_mulv_g": "g", "B_t2s_mulu": "two_tex",
              "B_var1_a": "a", "B_tmp2_off": "off", "B_satmul_v": "mulv", "B_mid_ba": "ba"}
def freeze(sp):
    f = f"{sp}/cap20/frozen.json"
    if os.path.exists(f): sys.exit("frozen")
    T = table(sp); P = {n: dict(form=fm, want=T[fm]) for n, fm in BLIND_FORM.items()}
    j = json.dumps(P, indent=0, sort_keys=True); open(f, "w").write(j)
    h = hashlib.sha256(j.encode()).hexdigest(); open(f + ".sha256", "w").write(h + "\n"); print("frozen", h)
def blind(sp):
    o = f"{sp}/cap20/blind_score.txt"; f = f"{sp}/cap20/frozen.json"
    if os.path.exists(o): sys.exit("already scored:\n" + open(o).read())
    j = open(f).read(); assert hashlib.sha256(j.encode()).hexdigest() == open(f + ".sha256").read().strip()
    L = []; t = [0, 0]; tf = [0, 0]
    for n, p in sorted(json.loads(j).items()):
        got = samples(f"{sp}/cap20/blind/out/{n}.va.ta3d"); ok = got == p["want"]
        fo = [ (fields(a)["tex2"], fields(a)["second"], fields(a)["lod"], fields(a)["offset"]) for a in got] == \
             [ (fields(a)["tex2"], fields(a)["second"], fields(a)["lod"], fields(a)["offset"]) for a in p["want"]]
        t[0] += ok; t[1] += 1; tf[0] += fo; tf[1] += 1
        L.append(f"{n:12} {'RIGHT' if ok else 'WRONG'} fields {'ok' if fo else 'WRONG'}  form {p['form']}: want {p['want']} got {got}")
    L.append(f"BLIND cap20 sample group byte for byte {t[0]}/{t[1]}; decoded fields (tex2, second, lod, offset) {tf[0]}/{tf[1]}")
    open(o, "w").write("\n".join(L) + "\n"); print("\n".join(L))
if __name__ == "__main__":
    a = sys.argv[1:]; sp = a[1] if len(a) > 1 and a[0] != "decode" else SPD
    if not a: print(__doc__)
    elif a[0] == "table":
        for k, v in table(sp).items(): print(f"{k:8} {v} {[fields(x) for x in v]}")
    elif a[0] == "decode":
        for x in samples(a[1]): print(x, fields(x))
    elif a[0] == "freeze": freeze(sp)
    elif a[0] == "blind": blind(sp)

# ---------------------------------------------------------------- cap23: canonical forms (SAMPLE-NOTES 4)
# Rules fixed on the cap23 fit runs: word 1 bit 25 lod(1)/bias(0); word 1 bits 8-11 = LOD/bias source (8 literal, 1 uniform;
# a varying source = 3-word form, word 0 bits 24-25 set, word 2 800c1100); computed coordinate clears word 0 bit 28, sets
# bit 15; result consumed by a multiply: word 1 low byte 0x20 (uniform / literal) or 0x21 with word 0 +0x04400000 (varying);
# zero offset = no offset (plain form); the texture binding is not in the group (PDS descriptor DMA, 8 bytes per binding).
B23 = {"B_b_v_mu": ["3308303e 40400020 800c1100"], "B_o0_l_u": ["3008303e c2400108"], "B_l_v_mv": ["3748303e 42400021 800c1100"],
       "B_t3_sh": "t3", "B_l_t_v": ["2308b03e 42400008 800c1100"], "B_o0_b_v": ["3308303e 40400008 800c1100"], "B_t4_mu": "t4",
       "B_b_k_mv": ["3448303e c0400821"], "B_t_only1": ["3008303e c2400808"], "B_b_t_v": ["2308b03e 40400008 800c1100"]}
def freeze23(sp):
    f = f"{sp}/cap23/frozen.json"
    if os.path.exists(f): sys.exit("frozen")
    P = {n: (w if isinstance(w, list) else samples(f"{sp}/cap23/fit/out/{w}.va.ta3d")) for n, w in B23.items()}
    j = json.dumps(P, indent=0, sort_keys=True); open(f, "w").write(j)
    h = hashlib.sha256(j.encode()).hexdigest(); open(f + ".sha256", "w").write(h + "\n"); print("frozen", h)
def blind23(sp):
    o = f"{sp}/cap23/blind_score.txt"; f = f"{sp}/cap23/frozen.json"
    if os.path.exists(o): sys.exit("already scored:\n" + open(o).read())
    j = open(f).read(); assert hashlib.sha256(j.encode()).hexdigest() == open(f + ".sha256").read().strip()
    L = []; t = [0, 0]
    for n, want in sorted(json.loads(j).items()):
        got = samples(f"{sp}/cap23/blind/out/{n}.va.ta3d"); ok = got == want; t[0] += ok; t[1] += 1
        L.append(f"{n:12} {'RIGHT' if ok else 'WRONG'} want {want} got {got}")
    L.append(f"BLIND cap23 sample groups byte for byte {t[0]}/{t[1]}"); open(o, "w").write("\n".join(L) + "\n"); print("\n".join(L))
if __name__ == "__main__" and sys.argv[1:2] == ["freeze23"]: freeze23(SPD)
if __name__ == "__main__" and sys.argv[1:2] == ["blind23"]: blind23(SPD)
