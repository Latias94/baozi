# Qualify shared acquisition corrections

Runtime `ab1927b8` completes three shared input repairs: retry nonfatal
Interrupted reads on the same opened object, reserve initial snapshot storage
only from an exact length, and apply a selected format's raw cap to verified
consumed primary bytes. Two reversed file comparisons establish gains on large
repeated OBJ Import and Pipeline. The final original comparison still has
10/12 paths above 3x Assimp, so the parent goal remains active.

## Product behavior and source identity

The three implementation commits and their actual red-to-green checks are:

- `fc924e6a`: [Interrupted reads](2026-11-18-interrupted-asset-reads.md) reuse
  the original reader, control checkpoints, work admission and byte credit.
- `87c7686b`: [Stale length hints](2026-11-18-stale-asset-length-hints.md) no
  longer force a speculative whole-buffer allocation. Exact and incremental
  reader storage retain their actual capacity accounting.
- `ab1927b8`: [Selected primary caps](2026-11-18-selected-primary-byte-cap.md)
  check actual input after EOF. Historical attempted acquisition credit and
  the original caller limit remain in the same ledger.

These are common acquisition and extension responsibilities. Format adapters,
numerical kernels, source-domain policy and global terminal-cause precedence
are unchanged. The user's separately owned review file remains untouched.

All 1,069 qualification inputs and 602 ordinary inputs match both working
files and committed Git blobs at `ab1927b8726195240a8eb1342a13271ef30d9e30`.
The ordinary executable is 5,345,904 bytes, SHA-256
`b2b052f6f53992a90eff3019559d68fa0e6365312ccd835a4b575baa2b672c16`.
The established isolated source is restored after building; root source stays
frozen through subsequent checks and collection.

## Integrated behavior and actual packages

Rust 1.95 all-feature workspace nextest passes 2,949 tests with six existing
skips. All 29 doctests, strict workspace all-target/all-feature Clippy,
formatting and diff checks pass. Assets passes 145 with one existing skip;
Scene passes ten including the independent format. Fuzz passes sixteen
library tests and every binary compiles.

Ten actual offline archives match all 613 current Rust members and ten
READMEs. Twelve package feature configurations execute; the extracted-product
independent format passes eight tests. glTF conformance passes eight with its
existing exporter test ignored. The unchanged pinned Assimp F32/F64 builds
also pass all ten/seven CTest cases. No package or branch is published.

`shared-acquisition-final-20261118-*` under the machine-local review directory
retains the source association, full commands, build, packages, archive member
hashes and raw observations. Each completed step verifies the same inputs.

## Matched file-path comparison

Reference is the preceding complete `c00b1615` executable, SHA-256
`cba2e3755baf69d8a12aea3f86bbb115fdcfb7fb67d3e26900db3784bde4fcbd`.
The candidate uses the same Rust 1.95 O3/ThinLTO/CGU1/System/unwind settings,
eight original cases and four original file endpoints. Each retains twenty
fresh children after three excluded children, with reference then candidate
and reversed candidate then reference. Every original semantic and precision
check passes. Agents, builds, tests and other collectors are absent during
timing. The [64-row export](2026-11-18-shared-acquisition-file-paired.csv)
retains all medians, IQRs and contemporaneous Assimp controls.

Times below are microseconds, round one / round two:

| File endpoint | Reference | Candidate | Repeated result |
| --- | ---: | ---: | --- |
| OBJ16384 Import | 2,588.1875 / 2,550.6045 | 2,468.7910 / 2,432.8960 | Gain beyond both IQRs |
| OBJ16384 Pipeline | 3,154.2080 / 3,248.9380 | 3,064.4380 / 3,018.3955 | Gain beyond both IQRs |
| OBJ16384 Extract | 42.5000 / 42.5835 | 47.6455 / 46.8965 | Nominal increase; only round two separates |
| Grid128 Pipeline | 10,788.4380 / 11,057.7500 | 10,825.7500 / 10,719.9375 | No repeated separation |
| STL1024 Pipeline | 168.7915 / 175.1460 | 180.3960 / 184.3120 | Nominal increase without repeated separation |

Two paths improve under the existing one-microsecond/both-IQRs screen; zero
paths meet its repeated-regression rule. This is not equivalence. In
particular, OBJ16384 Extract rises by 5.1455/4.3130 us; the first difference
is below candidate IQR 6.4685 us, while the second exceeds both IQRs. The
matched experiment combines the three shared corrections and does not isolate
allocation growth as the cause of the gains. Other nominal changes remain in
the export.

## Complete current-source comparison

Two complete rounds retain the original fourteen cases and 110 paths, clocks,
fields, normal policies, precision controls and sample counts. All original
oracles pass, including separate F64 PLY. Baozi is faster on 60/59 paths and
within 1.2x on 66/72. Ten/twelve exceed 3x, with ten identities repeating.
The [220-row export](2026-11-18-shared-acquisition-complete-lanes.csv) records
every absolute median and IQR in nanoseconds.

| Memory endpoint | Baozi R1 / R2 (us) | Assimp R1 / R2 (us) | Ratio R1 / R2 |
| --- | ---: | ---: | ---: |
| OBJ1 Prepare | 29.7085 / 29.6870 | 4.6455 / 4.8545 | 6.395 / 6.115 |
| STL1 Import | 67.0000 / 70.5000 | 16.3545 / 16.2495 | 4.097 / 4.339 |
| GLB32 Import | 278.2915 / 276.7920 | 159.6665 / 159.9795 | 1.743 / 1.730 |
| Grid128 Pipeline | 10,342.3335 / 10,386.9165 | 8,328.2500 / 8,347.6665 | 1.242 / 1.244 |
| OBJ16384 Extract | 42.2290 / 41.3330 | 160.3960 / 170.5210 | 0.263 / 0.242 |
| PLY F64 neighbors Import | 97.9790 / 104.2915 | 137.2085 / 139.1460 | 0.714 / 0.750 |

The original three persistent breaches remain: OBJ1 Prepare in both IO modes
and STL1 memory Import. OBJ1 file Prepare is 26.0415/30.5835 us versus
4.6460/4.9790. Seven small Extract identities also exceed 3x in both rounds:

| Extract endpoint | Baozi R1 / R2 (us) | Assimp R1 / R2 (us) |
| --- | ---: | ---: |
| GLB1, file | 2.2915 / 2.4585 | 0.7295 / 0.7080 |
| GLB1, memory | 2.3330 / 2.2500 | 0.7500 / 0.6665 |
| STL1, file | 1.7290 / 2.0415 | 0.5420 / 0.6250 |
| PLY triangle, file | 1.8750 / 2.0215 | 0.5210 / 0.6660 |
| PLY triangle, memory | 1.9790 / 1.9795 | 0.5420 / 0.5625 |
| PLY F64 neighbors, file | 2.1040 / 2.0415 | 0.6670 / 0.6460 |
| PLY F64 neighbors, memory | 2.0205 / 1.9790 | 0.5000 / 0.6045 |

Round two additionally breaches Grid2 memory Extract and STL1 memory Extract.
Every such path stays in the comparison. These are new complete-source
observations rather than a matched memory-path treatment contrast. Earlier
exact-binary instruction/page observations do not establish a cause for this
new executable's remaining differences. No principal first-call latency repair
is claimed.

## Whole-child RSS and remaining work

The original Darwin Pipeline method uses three fresh memory-input children
per engine, without warmups. All checks pass and every median is below 3x.
The [RSS export](2026-11-18-shared-acquisition-rss.csv) retains exact bytes;
the values here are MiB.

| Input | Baozi | Assimp | Ratio |
| --- | ---: | ---: | ---: |
| OBJ16384 | 14.906250 | 25.640625 | 0.581 |
| Grid128 | 24.265625 | 36.296875 | 0.669 |
| GLB32 | 4.625000 | 2.906250 | 1.591 |
| PLY F64 neighbors | 3.562500 | 4.234375 | 0.841 |
| STL1024 | 3.687500 | 2.687500 | 1.372 |

This is current whole-process evidence, not a matched before/after memory
experiment or a measure of a single snapshot allocation. The shared IO
repairs, behavior, external products and measurement delivery are qualified.
The original timing criterion and 1.2x aspiration remain unmet; U9 and the
goal stay active.

A separate bounded design audit identifies an actual primary-only shared
backing cut for memory AssetIo: retain an already opened immutable Arc and
keep reader/dependency storage at their real owners. That cut is unimplemented
and has no measured benefit here. The formal memory endpoint already calls
`read_bytes`; a sidecar-bundle `read_asset` benefit must be measured separately.
