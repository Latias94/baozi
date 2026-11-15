# Locate CPU and faults at matching small-model endpoints

Current small OBJ Prepare has substantial first-use user and system CPU, followed by a smaller
persistent execution difference. This observation does not identify a new removable validation,
accounting or publication step. A fresh source review also rejects the specific hypothesis that
Prepare still registers dynamic semantic keys. Do not repeat that deletion or select another
layout/inline/empty-owner treatment from these numbers.

The qualified production runtime remains `f793f56`. No production source changes or performance
wins are part of this report. The [complete ordinary comparison](2026-11-15-obj-direct-corner-sources.md)
still has four repeated paths above the parent timing limit; the active goal remains unfinished.

## Matched boundaries and qualification

Both private callers retain their original memory Import/Prepare start and stop clocks. Each
reads `getrusage(RUSAGE_SELF)` immediately outside those clocks. The CPU interval is slightly
wider than wall time and includes clock/sampling overhead; CPU counters have microsecond
resolution. There is no overhead subtraction. Report observation, serialization and destruction
retain their original positions outside the clock, except local preparation-report destruction
already belonging to the maintained Prepare endpoint.

Each fresh child performs 38 complete new calls: first at index zero, four excluded calls,
32 retained subsequent calls, and one final checked call. Every call creates a new actual import,
Scene and operation. Prepare follows its own complete import, which is outside its timer.
This is not reuse of a prepared Scene. Summary fields other than `stage_ns` must agree across
all 38 calls; the first and final reports also pass the maintained analytical and precision
validator. Subsequent results first take a median within each child, then aggregate children.

Two rounds reverse case order and alternate engine order. Each case/engine/round excludes
three fresh children and retains twenty. All **276 children, 10,488 complete calls and 552
first/final analytical/precision checks pass**. No builds, tests, samplers or agents overlap
collection. The three original cases are OBJ1 Prepare, OBJ1024 Prepare and STL1 Import;
STL retains its original Position/preserve request.

Baozi uses Rust 1.95.0, O3/ThinLTO/one codegen unit/System/unwind at the established isolated
source path. The only consumer overlay adds the endpoint resource reader; its safe library
does not acquire a new FFI dependency. FFI lives in the private driver. All external lock entries
match the original Assets lock. An initial fresh-lock selection of syn 3.0.10 was corrected to
the original 3.0.9 and rebuilt before collection. The overlay is restored afterward and all
881 original release inputs match both the isolated source and main checkout.

Assimp uses its unchanged current caller body and pinned 6.0.6 F32 static library. Only its
timed helper and private repeated-call main differ. The original semantic observations and
precision checks remain. Its static library SHA-256 is
`44ff73f87bc68864057d50401693b4de02c3aff860ef0a5c5d606fa2325fa485`.

Private executable SHA-256 values:

- Baozi: `e60465574aab8152e19a8db370d4b69a0b8a6b434eff04e8025111f5ef76d27b`.
- Assimp: `32478206252456fe2d2cf4f18941b3f6c57624da01d4b161b0bd8d95ad0e1859`.

These changed callers are diagnostic executables. Their wall times do not replace the ordinary
110-path comparison, and a different executable's first/subsequent values cannot price a
removable portion of the ordinary endpoint.

## First complete calls

Values are round-one / round-two medians. Times are microseconds; faults are counts. CPU medians
are summarized independently and need not sum exactly to the separately summarized wall median.

| Endpoint / engine | Wall | User CPU | System CPU | Minor faults |
| --- | ---: | ---: | ---: | ---: |
| OBJ1 Prepare, Baozi | 36.1250 / 36.5625 | 26 / 26 | 11 / 11 | 23 / 23 |
| OBJ1 Prepare, Assimp | 4.5000 / 4.7080 | 4 / 4 | 1 / 1 | 1 / 1 |
| OBJ1024 Prepare, Baozi | 66.0210 / 67.2295 | 55.5 / 57 | 11 / 11 | 23 / 23 |
| OBJ1024 Prepare, Assimp | 40.4370 / 42.4585 | 32 / 32 | 10 / 11 | 12 / 12 |
| STL1 Import, Baozi | 98.9790 / 89.1875 | 69.5 / 60 | 30 / 29 | 60 / 60 |
| STL1 Import, Assimp | 16.8960 / 17.2290 | 15 / 14.5 | 3 / 3 | 5 / 5 |

Small OBJ Prepare has appreciable dispersion: wall IQRs are 12.91675 / 10.37450 us in Baozi
and 1.81275 / 1.32250 us in Assimp. Its system-CPU IQRs are 1.25 / 1.25 us versus 0.25 / 0 us;
minor-fault IQRs are 1 / 1 versus 0 / 0. All reported first-call major-fault and context-switch
medians are zero. These facts do not support scheduler waiting as the main explanation or
identify missing thread/async execution.

The same 23-fault Baozi median for one and 1,024 faces supports a fixed first-use component
on this path. It does not identify each fault as an executable, heap or stack page, or establish
a per-fault time. The larger input has additional real user CPU; first use is not the entire
cost of the larger normal workload.

## Subsequent complete calls

| Endpoint / engine | Wall, R1 / R2 | User CPU, R1 / R2 | System CPU median | Minor-fault median |
| --- | ---: | ---: | ---: | ---: |
| OBJ1 Prepare, Baozi | 2.3750 / 2.4375 | 3 / 3 | 0 / 0 | 0 / 0 |
| OBJ1 Prepare, Assimp | 0.4590 / 0.5000 | 1 / 1 | 0 / 0 | 0 / 0 |
| OBJ1024 Prepare, Baozi | 32.7085 / 32.85425 | 33 / 33 | 0 / 0 | 0 / 0 |
| OBJ1024 Prepare, Assimp | 25.20825 / 25.2395 | 25 / 25 | 0 / 0 | 0 / 0 |
| STL1 Import, Baozi | 7.8645 / 7.9065 | 8 / 8 | 0 / 0 | 0 / 0 |
| STL1 Import, Assimp | 3.80225 / 3.81275 | 4 / 4 | 0 / 0 | 0 / 0 |

The original duties remain in these fresh calls. Their lower times reject treating all
first-call latency as an intrinsic budget or validation requirement. Persistent endpoint work
also remains. Microsecond CPU quantization and the boundary syscalls are especially material
for submicrosecond Assimp preparation; use the original wall clock for that observation.
There is no product prewarming or first-call/subsequent cross-engine performance claim.

## Fresh source review and next boundary

A separate bounded agent traces the actual Prepare path and its Assimp counterpart, checking
27 current production files against `f793f56`. It selects **zero new implementation hypotheses**.
Postprocess uses four fixed enum ordinals directly in the original numerical ledger. Dynamic
semantic registration and its lower lookup directory were already deleted in the fixed-role
and dense-numerical-owner changes. The current three numerical backing Vecs are actual storage,
work and terminal rows, not that deleted catalog. Their remaining implementation price is
unknown; their mere presence does not establish a main root cause.

The review also confirms that the one-face normal path performs no grouping/cursor workspace,
the default control installs no token/observer/deadline, and unchanged numerical owners are
already shared. Assimp mutates its existing mesh field and uses smoothing scratch, without
Baozi's detached edit facts and failure-preserving completion. The usefulness of those different
obligations and the price of their implementation remain separate questions.

A following private native page-trap attempt tries to map first-access code pages while keeping
the same executable. Both its whole-`__TEXT` attempt and narrower `__text` retry time out; the
parent kills each process. It produces no usable page identities and is abandoned. It supplies
no fault-category conclusion, timing result or code-change justification. Do not turn this
failed locator into a new tracing framework or claim an executable-page partition from it.

The demonstrated format-local OBJ normalization cause and its 8–10% Grid repair remain valid.
This report narrows the small-endpoint question to first-use execution plus persistent actual
work, but does not complete its causal partition or establish another adoptable rewrite.
No additional blanket accounting removal, key-registration deletion, layout sweep or hidden
warmup follows from the present evidence.

The [288-row export](2026-11-15-endpoint-cpu-faults.csv) retains every measured boundary and
counter with IQRs. Machine-local `current-endpoint-rusage-{build-manifest,receipt,summary}.json`,
the exact Rust/C++ overlays and all child responses are under
`target/review/format-depth-execution/`. The fresh source memo is
`.git/baozi-review/format-depth-execution/current-prepare-fresh-cause.md`; the failed native
locator has a separate `endpoint-text-pages-build-manifest.json`. No runtime requalification
or new complete RSS campaign is claimed for unchanged production source.
