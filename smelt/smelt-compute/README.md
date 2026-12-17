# smelt-compute

A compute (CDM) dispatch built from our own tables. It is a port of `pvr/tools/pds.py` (`build`, `own`). For what is
measured and what is inferred, see `pvr/PDS-NOTES.md`; section 9 there has the 7 phone runs. The crate is std only.
The library has no driver code. The example submits the job through `smelt-kmd`. For now the crate has its own
`[workspace]` and is not a member of `../Cargo.toml`.

```
src/lib.rs               PDS words (dout, jump?, halt?) and their data words (DOUT D/U sources, src1 word) from fields;
                         CdmBlock (8-word stream block); Layout (OWN_LAYOUT, VENDOR_LAYOUT); Spec -> Job (words by
                         address, page records in va.bin format, FW command); FwCmd; ContextData; UNKNOWN_* constants
examples/compute.rs      run 7 through smelt-kmd: only vendor buffer 8 (from va.bin at run time), --dry, --write-own
tests/pds_py.rs          records == `pds.py own` (run now) == the .own files that ran; vendor layout == 6 captures
tests/rawcompute.rs      packets, context data, FW command and GPU memory == pvr/rawcompute.c (run 7), via
tests/rawcompute_shim.c  rawcompute.c unchanged with faked system calls (cc at test time); call order == phone log
```

API: `build(&Spec::new(code_bytes, workgroups, &[Buf { va, size }], &constants))` returns a `Job`. That uses run 7's
choices: our tail, block-2 program = one end group, and our addresses. The code length runs to the last non-zero
word, and that word must end a group.

Refused, not guessed:
- more than one buffer (only the 3-word descriptor is measured);
- 0 or more than 64 constants;
- 0 workgroups;
- code longer than one page.

Stream word 6, block 2's 8 DMA words, the K0 values and FW command +0x08..+0x14 and +0x54 are copied, and named
`UNKNOWN_*`. The `1` at +0x54 follows rawcompute, which ran; PDS-NOTES writes +0x50.

## Build and test (offline)

```sh
export PATH=$HOME/.rustup/toolchains/nightly-2026-11-03-aarch64-apple-darwin/bin:$PATH
cd smelt/smelt-compute
cargo test --offline
SMELT_COMPUTE_DATA=/path/to/scratchpad cargo test --offline -- --nocapture
cargo clippy --offline --all-targets
cargo build --offline --release --target aarch64-linux-android --example compute
```

`SMELT_COMPUTE_DATA` is the folder that holds `own/` (va.bin, chain5.bin, chain5_same.txt, *.own),
`pvrcompute/out/*.va` and `raw10/r7.txt`. This is vendor data: never put it in the repository. Without it the tests
print SKIP and pass. The tests need `python3` and `cc`.

Checks, with the data present:
- own files: 12 of 12 byte for byte. That is 6 configurations, each against `pds.py` and against the file:
  runs 3-7, plus vt_s, which never ran.
- captures: 6 of 6.
- rawcompute: 11 of 11.

The clean-up order differs from rawcompute. rawcompute destroys heaps 0 and 2-15 before it frees its 4 base buffers;
smelt-kmd frees every buffer before any heap. So after the kick the packets are compared as a set.

What these checks do not cover:
- What the GPU does with the job.
- rawcompute's diagnostics after the wait (6.29, 1.11): left out.
- The timeline name and the fence name: no packet carries them.

## On the phone (iOS shut down)

Use a folder with `compute`, `va.bin` (= pvrcompute/va_compute.bin), `chain5.bin` and `chain5_same.txt`:

```sh
./compute --dry                         # packets only
./compute chain5.bin chain5_same.txt    # expect RESULT words=1024 expected=1024 written_outside=0, DONE
./compute --write-own r7rust.own        # also writes the records: rawcompute --submit-own r7rust.own 0x100 chain5_same.txt
```

It keeps smelt-kmd's rules:
- A bad input stops it before the first bridge call.
- A failed call, or a fence that has not signalled after 2 s, poisons the device, and nothing is freed after that.
- Otherwise it cleans up children first.
