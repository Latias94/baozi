# Read final OBJ Corner channels from actual parsed sources

OBJ optional UV/Normal channels now retain their original native source coordinates and borrow
the parsed pools through synchronous submission. The existing checked numerical source writes
the same final dense Corner attributes. Segment-local compact values, source sorting, local
selector numbering and their remap storage are removed. Position's source-identity compaction,
colors, topology, materials, source profile and metadata retain their actual responsibilities.

This is a format-local representation replacement. Core's writer, schema/count/finite checks,
original operation, admission and cancellation protocol are unchanged. The
[plan](../plans/2026-11-15-0730-refactor-obj-corner-sources-plan.md) separates it from the
[preceding transport-only contrast](2026-11-15-obj-projected-transport.md), which kept the old
intermediates and showed no repeated gain. That unselected adapter is not an extra production path.

## Actual representation

Dense and general OBJ segment routes share one optional-channel builder. Each retained channel
owns one admitted `MeteredVec<usize>` in expanded corner order. Source references retain their
native coordinate width; no unrelated global source-ID narrowing is introduced. Position's dense
versus occurrence strategy now compares only its own actual storage costs, because optional
channels no longer have separate dense/general normalization algorithms.

Submission admits borrowed reader views only when any segment has a retained optional channel.
Inputs without UV/Normal allocate no view array. A reader borrows its actual parsed channel pool
and native references, handles bounded scalar requests across tuple boundaries, and copies bits
without conversion. Invalid or short source lookup returns a short count for Core's existing
typed rejection. No whole-field projection, allocation or parser reentry occurs in the callback.
The parsed pools and references outlive synchronous submission; the final Scene retains neither.

The existing parser still checks every numerical literal and actual source index, including
values omitted by projection. Source Normal/UV coordinates are independent of Position indices.
The segment key retains UV width, including an authored third zero component. Partial-channel
authority, diagnostics and whole-channel omission remain; native F32 bits and signed zeros
survive the final Corner write. Existing private tests now inspect actual source coordinates
and final bit patterns rather than obsolete compact numbering or deleted loop transcripts.

The old Grid128 intermediates contained 919,572 initialized value/selector bytes. That number
is not the new memory saving: native `usize` references are wider than old `u32` selectors, and
borrowed-view storage is real admitted memory. The complete original `VertexReference` buffer
is not kept alive solely for these optional fields. Actual process memory and invocation peaks
must be reported separately from deleted storage formulas.

## Measurements and decision

The actual representation replacement produces **two repeated gains and zero repeated
regressions** in the 24-path paired memory comparison. Grid128 Import and Pipeline both
improve in two rounds by more than each variant's IQR. All analytical output and precision
oracles pass. The [48-row paired export](2026-11-15-obj-direct-corner-paired.csv) includes all
paths and both variants' own Assimp observations.

Microsecond medians, round one / round two:

| Memory path | Before | After | Before IQR | After IQR |
| --- | ---: | ---: | ---: | ---: |
| Grid128 Import | 11392.8330 / 11569.3545 | 10478.3125 / 10440.3545 | 437.3755 / 556.1980 | 397.49975 / 422.53125 |
| Grid128 Pipeline | 11481.0835 / 11562.2295 | 10612.2705 / 10558.8540 | 450.07375 / 367.0205 | 350.8965 / 326.1045 |
| Repeated16384 Import | 2656.0835 / 2656.8125 | 2659.5830 / 2530.0415 | 112.6460 / 141.8540 | 122.07225 / 187.03175 |
| OBJ1 Prepare | 45.0005 / 43.8540 | 38.6870 / 42.0000 | 8.16675 / 11.35425 | 10.24025 / 9.76125 |

Grid Import saves 914.5205 / 1129.0000 us, or 8.03% / 9.76%. Grid Pipeline saves
868.8130 / 1003.3755 us, or 7.57% / 8.68%. Repeated has no optional channels and no repeated
change. Small preparation also has no repeated change. Unlike the earlier transport-only
contrast, the candidate removes the optional-channel normalization itself. This establishes
that unnecessary format-local intermediate work contributes materially to Grid's gap; it
does not price each removed loop or identify every remaining source of delay.

Both ordinary executables use the same absolute isolated source path, Rust 1.95.0,
O3/ThinLTO/one codegen unit/System/unwind, original corpus and public clocks. Twenty fresh
children per engine/path follow three excluded children; round two reverses variant order.
There are no concurrent builds, tests, samplers or agents during collection. The reference
is the exact qualified `a0ec688` runtime, unchanged by documentation commit `6890359`.
The candidate changes exactly three OBJ Rust files. No Core or other-format source changes.

The separate complete fourteen-case/two-round 110-path campaign passes every output/precision
oracle. The [220-row complete export](2026-11-15-obj-direct-corner-lanes.csv) records all absolute
medians and IQRs. Selected current values in microseconds:

| Complete path | Baozi R1 / R2 | Assimp R1 / R2 |
| --- | ---: | ---: |
| Grid128 Import, memory | 10326.6460 / 10459.6665 | 7775.8750 / 7898.1460 |
| Grid128 Pipeline, memory | 10639.8960 / 10663.4170 | 8852.0835 / 8773.3750 |
| Repeated16384 Import, memory | 2466.8540 / 2642.9580 | 2552.5835 / 2614.9795 |
| OBJ1 Prepare, file | 39.4580 / 41.2500 | 5.6045 / 5.7910 |
| OBJ1 Prepare, memory | 39.0420 / 40.6250 | 5.2290 / 5.5840 |
| STL1 Import, memory | 79.7500 / 90.0830 | 14.9785 / 16.5000 |
| STL1 Pipeline, memory | 128.1875 / 136.6665 | 36.7500 / 35.4165 |

Grid Import is 1.3280 / 1.3243 times Assimp, and Pipeline is 1.2020 / 1.2154. The same
four small-model identities exceed 3x in both complete rounds. Round two also crosses 3x for
GLB1 memory Extract and STL1 memory Extract; they are not repeated identities and do not become
claimed regressions or disappear from the export. Total observations above 1.2x are 40 / 41,
and above 3x are 4 / 6. The parent goal remains unfinished; small first-use and changed-preparation
costs have not been repaired by this format-local cut.

The unchanged whole-child Darwin peak RSS method retains three successful samples per case:

| Case | Baozi median, MiB | Assimp median, MiB | Baozi / Assimp |
| --- | ---: | ---: | ---: |
| Repeated16384 | 15.218750 | 25.609375 | 0.5943 |
| Grid128 | 24.500000 | 36.281250 | 0.6753 |
| GLB32 | 4.812500 | 2.906250 | 1.6559 |
| PLY F64 neighbors | 3.812500 | 4.265625 | 0.8938 |
| STL1024 | 3.875000 | 2.687500 | 1.4419 |

Grid grows from the preceding same-method 23.968750 MiB to 24.500000 MiB: 557,056 bytes
or 0.531250 MiB, approximately 2.22%. The preceding IQR is zero and the new IQR is 8,192 bytes,
so this process-peak increase is visible beyond both IQRs. These are sequential qualification
observations, not a randomized memory attribution experiment. The wider native source references
and changed lifetime mix are real; no net memory-saving claim is made. Retain the simpler source
representation and separated 8–10% Grid time gain with this explicit memory tradeoff. All five
same-method RSS ratios remain within the original gate.

The ordinary executable shrinks from 5,702,448 to 5,685,200 bytes. Reference SHA-256 is
`81b7495b28e79db8c7b962e822361e8dac00b477a9f9a1dfb160bf9570be5cad`;
candidate SHA-256 is `d5382dc9807f2d6f0b181b1446380881503fc811cc0dc275e24d9a47875b4f4c`.
File size is not a latency metric.

## Qualification

All 197 OBJ tests pass. The frozen source also passes 2,880 workspace tests/six skips, 145 Assets
tests/one skip, nine Scene tests including independent extension and sixteen fuzz tests. Strict
workspace/Assets Clippy, docs, all fuzz binaries, four formatting scopes and installed Rust 1.100
library Clippy pass. Twelve offline package consumer configurations build and execute; independent
format tests pass eight and glTF conformance passes eight/one skip. Ten actual archives contain
439 Rust source files identical to the frozen checkout.

The bounded independent review finds no actionable correctness defect after inspecting actual
native coordinates, tuple splits, partial channels, UV width, finite source checks, admission,
source lifetime, all-none and mixed-segment reader alignment. It is a static review; the executed
checks above provide the qualification evidence. No source changed after freezing and measuring.
Machine-local `obj-direct-corner-*` artifacts under
`target/review/format-depth-execution/` retain frozen source and verification; the bounded
independent review is `.git/baozi-review/format-depth-execution/obj-direct-corner-correctness-review.md`.
