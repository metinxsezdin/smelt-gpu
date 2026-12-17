# Compiler run list 2 on the GPU (SP/ccown2, 2026-12-17)

smelt-shaderc fragment programs patched into rawtri's fragment program at 0xe000249680 (all patch records lie in
0x249680-0x2496e0, the program and its zero tail). `SP/fragrun/rawtri` with `SP/fragrun/tri.cmd` + `tri_va.bin`,
readback copy on (3 fences: TA, 3D, TDM). iOS off before each run; fence status 1, fault 0x0, device status 1, uptime
never back. Logs `SP/ccown2/runs`. Patches hold vendor old words: not in the repo.

| # | Patch | Words | Expect | Fences TA / 3D / TDM (us) | Result |
|---|---|---|---|---|---|
| 1 | cc5_quarter | 17 | 31261708 | 15 / 6 / 449 | PASS 1024/1024 |
| 2 | cc10_abs | 25 | 4317265f | 24 / 15 / 345 | PASS |
| 3 | cc6_keep | 16 | 5a193519 | 29 / 22 / 23 | PASS |
| 4 | cc7_b01 | 17 | 19353519 | 16 / 8 / 781 | PASS (main expectation, not the alternative 19193519) |
| 5 | cc8_fmachain | 23 | 4e7e4e7e | 1235 / 22 / 21 | PASS |
| 6 | cc9_dot (`--kick 00406080 0`) | 19 records | 74747474 | 19 / 8 / 742 | PASS |

**[meas]** Program growth past the 15-word base works (up to 25 words). Bit 75 keeps a result in the low f16 half;
bit 79 selects the high half (run 4); an f32 temporary read as an fma C source (run 5) and the dot chain (run 6) are
right. (One extra invocation before run 2 stopped at rawtri's usage check, a quoting slip of the runner; nothing was
submitted, log `usage_error_noop.txt`.)
