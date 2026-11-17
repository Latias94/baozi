# Separate current first use from persistent work

Current small STL Import approaches Assimp after identical repetition treatment:
4.375µs versus3.458µs in both rounds. GLB32 does not: its subsequent complete
Imports remain91.208/94.333µs versus49.52075/52.75025µs. Treat the tiny first-use
problem and the larger primitive-scaling problem as separate investigation
targets. Neither result is a new ordinary speedup or completed timing goal.

The measured source is `1d5496ca`, including the
[text-location ownership fix](2026-11-17-text-diagnostic-location-owner.md).
Assimp stays6.0.6 at `a79ff6bbce54d3e01186a918dc6374ed55317426`.
The previous complete ordinary110/RSS/archive authority remains
[`4cf352e0`](2026-11-17-real-primary-binding.md). These private callers have
different linker contexts from those normal CLI workers; their observations
cannot replace the complete ordinary matrix.

## Same treatment in both libraries

Reuse the maintained complete `measure_file` and `comparison::run` functions.
The private callers choose Import or Prepare before the maintained clock.
No library body, work limit, input, field selection, precision policy or
analytical oracle changes. Both sides retain their original build profiles:
Rust1.95/O3/ThinLTO/CGU1/System/unwind and the pinned F32 Assimp static library
with its original AppleClang/O3/NDEBUG flags.

Every call creates a new actual importer, request, input binding, Scene,
operation and report. No parsed result, Scene or generated value is reused.
Each child performs first, four excluded calls,128 retained calls and last.
Use23 fresh children per engine/case/round, excluding three and retaining20;
reverse case order in round two and alternate engine order per child.
Each child contributes one subsequent median, not128 independent samples.

The initial historical private lock is rejected by `--locked` before compilation.
Preserve that failure, seed the current maintained consumer lock, resolve only
the private caller offline, and verify all61 external package versions/checksums
match the ordinary consumer lock. No product lock or dependency changes.
A new1073-input freeze qualifies the corrected locked build; the initial freeze
and error remain separate. All inputs stay unchanged through both collections.

Four original cases run both endpoints. The same already-built programs then
run originalGLB32 Import as a separately declared follow-up; the earlier samples
are not rewritten. All **828 children /110,952 complete calls** succeed.
Every call's non-time summary matches its engine's first result. All **1656
first/last observations** pass the maintained analytical/precision validator.
Those are returned source/output observations, not full per-call bit digests.
Builds, tests, agents and other samplers end before collection.

## Absolute values

Microseconds, round one / round two. First and subsequent columns use the same
caller in both engines. The [108-row CSV](2026-11-17-current-first-use-and-throughput.csv)
retains first, subsequent-child-median and last medians and IQRs.

| Original memory endpoint | Baozi first | Assimp first | Baozi subsequent | Assimp subsequent |
|---|---:|---:|---:|---:|
| STL1 Import | 71.0625 /60.2915 | 15.854 /17.062 | 4.375 /4.375 | 3.458 /3.458 |
| OBJ1 Import | 107.354 /105.209 | 758.396 /740.479 | 8.833 /8.82325 | 123.9375 /124.01025 |
| OBJ1024 Import | 252.104 /267.729 | 887.7705 /889.937 | 126.23975 /125.36475 | 214.58325 /214.31275 |
| GLB1 Import | 200.5 /203.333 | 121.479 /124.8955 | 23.22925 /23.22925 | 33 /33 |
| GLB32 Import | 295.479 /300.625 | 157.375 /171.0625 | 91.208 /94.333 | 49.52075 /52.75025 |
| OBJ1 Prepare | 33.125 /34.0005 | 4.9375 /5.4585 | 1.75 /1.75 | 0.48975 /0.4585 |
| OBJ1024 Prepare | 60.9795 /64.3335 | 41.5 /43 | 35.11425 /35.375 | 25.3335 /25.39575 |
| GLB1 Prepare, preserve | 0.9165 /0.9165 | 0.375 /0.375 | 0.042 /0.042 | 0.084 /0.084 |
| STL1 Prepare, preserve | 0.667 /0.958 | 0.291 /0.2915 | 0.042 /0.042 | 0.083 /0.083 |

Tiny preserve results approach timer resolution and establish no zero-cost
claim. The repeated-call treatment jointly changes code residency, allocator,
cache and branch state. It does not isolate a pure page penalty, allocator
price or removable initialization stage. In particular, do not compare warm
Baozi with first-call Assimp or subtract these values from another executable.

STL's subsequent difference is0.917µs. Small changed OBJ Prepare still has a
subsequent difference of1.26025/1.2915µs; repetition does not eliminate its
actual numerical, storage, reporting and publication differences. These
observations do not forecast equivalent savings from deleting a check.

## The separate GLB32 direction

Read the actual unchanged original GLB JSON chunks. Both models contain two
nodes, one mesh, four accessors, four buffer views, the same three unique
attribute/role references, one index accessor, and no animation or skin.
GLB1 contains one primitive and772 JSON bytes; GLB32 contains32 primitives
and2880 JSON bytes.

The subsequent Import medians therefore grow by67.97875/71.10375µs in Baozi,
versus16.52075/19.75025µs in Assimp. This is descriptive scaling between two
existing models, not a controlled price for one source responsibility. The
changed declaration bytes, per-primitive descriptors, final field construction,
allocation/accounting and relation work still need separate attribution.

The next cheap discriminator is a pair of coarse, disjoint boundaries around
format-local JSON admission/typed declarations and shared final geometry
retention on this current repeated workload. Do that before selecting either
a JSON parser replacement or a public shared-payload interface. The prior
payload-sharing idea was deferred pending price evidence; no final-buffer
sharing implementation is selected by these totals alone.

## Exact callers and receipts

| Diagnostic caller | SHA-256 |
|---|---|
| Baozi | `5d1d8c60bb0cb5344d8fb696d7b573ded4239b2a423a2022d2c8f2f24f93ae5c` |
| Assimp | `2bb3da3489ca8773f7c1929f89d1c5168c4aa551fd61ccc7331d3707e33c2dfb` |

Machine-local `current-paired-endpoints-20261117-*` records the build, corrected
source freeze, initial lock failure and verified observations.
`current-paired-{import,prepare}-20261117-*` holds the initial four-case samples;
`current-paired-glb32-import-20261117-*` holds the independent follow-up.
All live processes have ended. No production optimization, new ordinary ratio,
RSS change, archive qualification, push, PR or completed parent goal follows.
