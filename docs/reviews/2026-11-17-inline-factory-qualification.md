# Current qualification after inline factories and closed writers

Runtime `971c3f05be0ddd2844a4e9df4fccbd2f260cd692` passes every original
model/precision oracle in two complete 110-path rounds. The same three paths
remain above 3x in both rounds: OBJ1 Prepare file/memory and STL1 memory
Import. A fourth path, STL1 memory Extract, exceeds 3x only in round two.
The original timing goal remains unmet.

This qualifies the combined [geometry](2026-11-17-geometry-one-envelope.md),
[Appearance](2026-11-17-appearance-one-envelope.md) and
[closed-writer](2026-11-17-closed-factory-writers.md) changes. Their paired
comparisons retain their own scopes and conclusions. This complete current
comparison does not estimate the causal gain from each change.

## Exact source and method

The normal executable SHA-256 is
`5221bb0350f666325876ca6f0113cc73cc1d9f89518adf132a34bf5880fe57cd`,
5,428,752 bytes. Use the preserved probe, Rust 1.95.0 O3/ThinLTO/one codegen
unit/System/unwind and the original caller, fields, normal policy and clocks.
The ordinary 1,013-input and qualification 940-input manifests overlap:
all **1,067 distinct inputs** match actual committed Git blobs and the working
tree. The qualification freeze records base `ed5eb336`; the separate committed
association records accepted runtime `971c3f05`. These are different stages
of the same reviewed candidate, rather than different runtime inputs.

Keep pinned Assimp 6.0.6 at
`a79ff6bbce54d3e01186a918dc6374ed55317426`, its original F32/F64 probes,
the original fourteen cases and all 110 file/memory paths. Each engine retains
twenty fresh-child samples after three excluded warmups. All agents, builds,
tests and recorders end before ordinary collection. Only after both timing
rounds finish, collect the existing five-case Darwin `time -l` whole-child RSS
method with three children per engine and no warmups. Then run packages
serially. No clock, affinity, allocator, source precision or case changes are made.

## Complete ordinary values

The [220-row export](2026-11-17-inline-factory-qualification.csv) retains every
path-round median, IQR and ratio. Selected medians, microseconds:

| Endpoint | Baozi R1 / R2 | Assimp R1 / R2 | Baozi / Assimp R1 / R2 |
| --- | ---: | ---: | ---: |
| OBJ1 Prepare file | 31.8750 / 32.7500 | 5.1040 / 4.8535 | 6.245 / 6.748 |
| OBJ1 Prepare memory | 34.6880 / 34.1045 | 5.5000 / 4.8750 | 6.307 / 6.996 |
| STL1 Import memory | 68.7915 / 74.2500 | 15.5625 / 15.8955 | 4.420 / 4.671 |
| OBJ16384 Import memory | 2,383.2495 / 2,365.8125 | 2,418.7920 / 2,497.4585 | 0.985 / 0.947 |
| OBJ16384 Extract memory | 41.3540 / 41.4790 | 182.4795 / 177.1660 | 0.227 / 0.234 |
| Grid128 Pipeline memory | 10,343.5415 / 10,273.3545 | 8,589.5835 / 8,585.3750 | 1.204 / 1.197 |
| GLB32 Import memory | 305.1040 / 288.7080 | 164.9995 / 151.0415 | 1.849 / 1.911 |
| STL1024 Import memory | 88.8125 / 96.1665 | 38.4790 / 39.0210 | 2.308 / 2.464 |
| PLY F64 Import memory | 90.1460 / 104.5625 | 125.3960 / 134.3545 | 0.719 / 0.778 |

There are **3 / 4 paths above 3x**, with the same three repeating. The extra
round-two STL1 Extract value is **1.6040 versus 0.5000 microseconds, 3.208x**.
Above the 1.2x aspiration there are **43 / 42 paths**, with 41 repeating.
Every path remains in the export, including very short endpoints and isolated
round failures. The 1.2x and original timing requirements are not achieved.

These source-specific observations replace the preceding complete authority at
[89ff7ea9](2026-11-16-sparse-selected-qualification.md). Historical campaign
differences are not paired treatment effects or evidence that the latest
protocol deletion improved ordinary latency.

## Whole-child peak RSS

The [five-row export](2026-11-17-inline-factory-qualification-rss.csv) retains
exact bytes and ratios. One MiB is 1,048,576 bytes. These are whole-process
peaks, including runtime and loader storage, rather than Scene-only allocation
measurements.

| Memory Pipeline case | Baozi MiB | Assimp MiB | Baozi / Assimp |
| --- | ---: | ---: | ---: |
| OBJ16384 | 15.03125 | 25.640625 | 0.586 |
| Grid128 | 24.359375 | 36.296875 | 0.671 |
| GLB32 | 4.734375 | 2.921875 | 1.620 |
| PLY F64 | 3.609375 | 4.265625 | 0.846 |
| STL1024 | 3.71875 | 2.68750 | 1.384 |

All five same-method RSS ratios are below 3x. GLB32 and STL1024 remain above
1.2x. This is a current comparison, not a paired memory-improvement claim.

## Behavior and actual artifacts

Current-source workspace nextest passes **2,907 tests, with six existing
skips**. All 29 doctests, workspace all-target/all-feature strict Clippy,
independent Assets 145 tests/one skip, Scene ten tests, fuzz library sixteen
tests, all fuzz-bin checks and final fmt/diff checks pass. The one removed
test exercised only the explicitly retired closed-writer continuation
guarantee; supported source, cancellation, first-cause and failed-edit
assertions remain.

Actual `scripts/check_packages.py --toolchain 1.95.0 --offline
--gltf-conformance` rehearsal passes. Ten real `.crate` archives contain the
exact expected set and bytes of **443 Rust source members**. Twelve feature
configurations build and execute against the staged registry artifacts.
The independent-format suite passes all eight tests; direct glTF conformance
passes eight with one existing export-only ignore. This supplies actual
artifact-consumer execution, rather than workspace feature unification.
The archive receipt records clean accepted commit `971c3f05` separately from
the pre-integration freeze base `ed5eb336`.

Machine-local `closed-factory-writers-20261117-*` retains the source review,
normal build, committed-input association, paired comparison, full validation,
complete timing and RSS receipts. Native instruction/page counts from
`89ff7ea9` remain historical; this campaign records no new native capture.
The next attribution must use the exact current executable. The parent goal
remains active and unachieved.
