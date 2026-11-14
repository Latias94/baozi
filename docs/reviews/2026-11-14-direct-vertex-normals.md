# Accumulate uniform Smooth normals directly by vertex

The uniform indexed Smooth route now accumulates each original face contribution into
vertex-owned state and finalizes after every face. It removes the face-cross cache,
Corner ordering and repeated candidate traversal. This is a common Postprocess algorithm
change; the implementation contains no format-specific branch.

Keep the change. Two final matched rounds establish four repeated gains on the original
24 affected paths and three on the supplemental missing-normal-grid paths, with zero
repeated regressions in either set. The large repeated OBJ's complete pipeline is about
3.24–3.26 ms against contemporaneous Assimp's 3.33–3.35 ms. Small-model preparation and
import residuals remain; this does not establish general parity.

## Confirmed responsibility defect

The [preceding domain correction](2026-11-14-compact-generated-normals.md) retained V
normal rows, but still allocated and initialized C temporary normals, F cached face
crosses and C+V order slots. Uniform indexed groups then required histogram, prefix,
scatter and a second Corner traversal before finalizing V values. The route already
had actual vertex identities and one smoothing group, so that transport did not
establish another necessary grouping fact.

Use direct accumulation for indexed Smooth inputs with 0 < V < C and absent or
uniformly nonzero groups. Iterate faces and their original corners once, adding each
contribution to the corresponding vertex. Finalize in vertex-ID order. No coordinate
welding, source-format inference, parallel reduction, cached result or proof flag is
introduced. Assimp 6.0.6's `GenVertexNormalsProcess` also organizes its output arrays by
`mNumVertices`; its spatial welding and in-place mutation remain different semantics.

F32 sources retain Neumaier accumulation and `unit_exact_source`, including when the
requested output is F64. F64 sources retain the complete logical-domain scale,
`AreaAccumulator3`, `area_add`, `area_finish` and `unit_estimate`. Original Corner
order within each vertex and original numerical error coordinates remain. Every
face finishes before vertex normalization. Source width does not follow output width.

Each state retains the first original Corner and real arithmetic state. Actual
capacity and `size_of` determine its scratch charge. Only V output rows are initialized.
If some vertices are unused, release the accumulator first, then expand the completed
values through the original indices into Corner output. Faces are not recomputed.
Failed allocation, work admission or control never retries the general algorithm.

Flat, nonindexed, V >= C, zero-group and mixed-group inputs retain their actual general
algorithm. The general kernel now returns unit and always writes Corner rows. Its dead
Vertex-output branch, coverage tracking and adapter truncation are deleted. General
ordering and independent numerical oracles remain; tests for the retired publication
branch are removed or migrated to real Corner writes.

## Actual work and control

The public work contract advances to `typed-scene-preparation-actions/v23`, with
semantic catalog revision 2 unchanged. Current documentation and independent
consumers use that label. Removed passes generate no compatibility charges.

Fused face actions include the three scatters and provenance accesses. Dense F32/F64
chunks contain at most nine/six faces; sparse F32/F64 chunks contain at most two/one.
Vertex finalization and necessary Corner expansion have separate bounded actions.
Every action remains within the existing 256-credit cancellation frontier.
Normally returned semantic failures still complete their real action; a failure at
Complete retains control precedence. Private provisional scratch contents are not
promoted to a public error-prefix protocol.

The existing 90-face real-runtime regression now observes sixteen completed actions
instead of the retired sorting/candidate schedule. It still checks cancellation,
first cause, the original Scene, zero publication and restored physical storage.
Direct-state denial completes zero initialization actions and cannot fall back to the
smaller legacy output envelope.

## Final matched comparisons

The initial ordinary candidate is
`57bae1977c5d07aef5bd2fe98d0a5658f226db8f6130f2452b3301f0ffa59d74`.
It predates removal of the dead general output branch; its two comparisons establish
two affected-path gains and three supplemental gains, with no repeated regression.
Those original receipts remain unchanged.

The final cleaned ordinary executable is
`09d59b28da1f0b0790902b1e4360e30400f51dbd0cf2ab1dd8aecce54b6516b9`,
6,055,408 bytes. The reference is the committed compact-domain runtime
`06a78e37c14cf32566c6dba108fe6bc925b31e313b8ab4507383443d35747f82`.
Both use Rust 1.95, O3, ThinLTO, one codegen unit, System allocation and unwinding.
All 611 release-build inputs are frozen across the actual Cargo artifact build and
collection. Two reversed-order rounds use twenty retained fresh children per engine/path
after three excluded children, the original numerical oracles, and pinned Assimp 6.0.6.
Builds, tests and collectors run serially. Every original semantic and precision check
passes. No clock, preparation policy or consumer implementation changes.

Original affected cases cover Prepare, Extract and Pipeline in both IO modes: 24 paths.
Two supplemental missing-normal grids cover Prepare/Pipeline in memory: four paths.
These supplemental inputs are separate from the original fourteen-case complete matrix.
The [48-row affected export](2026-11-14-direct-vertex-normals-lanes.csv) and
[eight-row supplemental export](2026-11-14-direct-vertex-normals-normal-grid-lanes.csv)
retain both IQRs, contemporary controls and source-treatment deltas.

Microseconds, round one / round two; memory input:

| Endpoint | Reference | Final direct candidate | Assimp in candidate run |
| --- | ---: | ---: | ---: |
| Missing-normal grid32 prepare | 168.229 / 166.0415 | 115.0625 / 115.312 | 282.4165 / 277.9585 |
| Missing-normal grid128 prepare | 2151.875 / 2150.1875 | 1271.2915 / 1271.229 | 6034.854 / 6056.708 |
| Missing-normal grid128 pipeline | 12215.813 / 12227.5835 | 11468.646 / 11371.833 | 13932.604 / 13980.500 |
| OBJ1 prepare | 40.9165 / 44.063 | 44.833 / 43.6045 | 4.9585 / 4.8545 |
| OBJ1024 prepare | 85.2495 / 87.604 | 79.6875 / 76.729 | 44.4795 / 44.417 |
| OBJ16384 prepare | 677.1045 / 682.0625 | 597.083 / 592.8955 | 528.625 / 529.521 |
| OBJ16384 extract | 42.6875 / 42.1665 | 44.354 / 44.292 | 177.4585 / 176.271 |
| OBJ16384 pipeline | 3381.375 / 3400.646 | 3255.417 / 3234.7705 | 3346.8335 / 3328.2495 |
| GLB32 pipeline | 408.1455 / 433.000 | 387.083 / 412.771 | 189.750 / 196.250 |

The large OBJ's Prepare and Pipeline improve beyond both variants' IQRs in both rounds
and both IO modes. The supplemental grids improve in both Prepare paths and the larger
Pipeline path. Other nominal differences, including OBJ1024 Prepare and OBJ16384 Extract,
do not separate in both rounds. No new repeated regression is established. The earlier
compact-domain extraction tradeoff still exists; this unit does not eliminate indexed
gathering into the application's expanded output.

## Qualification and actual corrections

The cleaned runtime passes all 2,892 workspace tests with six existing skips. Strict
workspace lint subsequently finds one old test binding for the now-unit-valued general
kernel result. Removing that binding and asserting `Ok(())` changes only one test file.
The final source association verifies every production input is unchanged; the exact
affected test passes, followed by strict workspace all-target/all-feature Clippy.
The complete workspace suite is not mechanically repeated for that test-only cleanup.

The earlier two runtime-prefix expectations were migrated to actual fused work; their
original failure receipt remains alongside the successful focused and complete retries.
An initial missing buffer arm and a temporary test array's lifetime were corrected in
the tests before the first successful qualification. Production checks are not weakened
to satisfy historical private scratch layouts or retired work counts.

| Executed check | Result |
| --- | --- |
| Cleaned Postprocess all-feature nextest | 344 passed, two existing skips |
| Workspace all-feature nextest on the same runtime | 2,892 passed, six existing skips |
| Final affected unit-return/control regression | One passed |
| Final Rust 1.95 strict workspace and assets Clippy | Pass, all targets and features |
| Warnings-denied workspace doctests | 29 passed |
| Independent assets and all-format Scene consumers | 145/one skip; nine passed |
| Fuzz library and all fuzz binaries | 16 passed; every binary compiles |
| Rust 1.100 strict workspace libraries | Pass |
| Workspace, assets, Scene and fuzz formatting | Pass |
| Actual offline archives | Ten crates, 446 exact Rust members |
| Archive-based feature consumers and external format | Twelve configurations execute; eight tests pass |
| Archive-based direct glTF conformance | Eight pass, one existing exporter skip |

A bounded independent static review of direct arithmetic, original-order accumulation,
width separation, physical ownership and completion precedence finds no reproducible
P1/P2. The reviewer runs no execution tools and is closed. Dedicated injection into the
unused-vertex expansion's allocation/cancel boundary is not added; successful production
expansion, generic scratch/control tests and static ownership tracing cover that route.
The 948-input final verification freeze includes the new private module.

## Complete current matrix and whole-child memory

Two final runs cover the original fourteen inputs and 110 paths with the same ordinary
executable, twenty retained fresh engine pairs per path and the original numerical
oracles. All checks pass. These current comparisons are distinct from the matched
treatment experiment above. The
[220-row complete export](2026-11-14-direct-vertex-normals-complete-lanes.csv) contains
all medians and IQRs.

Microseconds, round one / round two; memory input:

| Endpoint | Baozi | Assimp |
| --- | ---: | ---: |
| OBJ1 prepare | 43.5415 / 43.875 | 5.1045 / 4.833 |
| OBJ16384 prepare | 585.8745 / 591.125 | 528.7915 / 534.208 |
| OBJ16384 pipeline | 3278.7915 / 3276.7915 | 3355.354 / 3352.1875 |
| Grid128 import | 11237.208 / 11213.396 | 7679.229 / 7595.3125 |
| GLB32 import | 291.8545 / 315.0835 | 152.9375 / 154.2705 |
| GLB32 pipeline | 427.875 / 381.0625 | 195.354 / 193.8955 |
| STL1 import | 111.771 / 96.604 | 16.3755 / 15.146 |

The final large OBJ Prepare is about 1.108/1.107 times Assimp, and its complete
Pipeline is about 0.977/0.978 times. Both complete rounds still have 49 paths above
1.2, with 47 common identities. Seventeen/sixteen exceed three times; the same sixteen
identities repeat. This unit neither explains every fixed small-task cost nor closes
the active overall performance goal.

The independent unchanged Darwin whole-child RSS method retains three observations
per engine/case. All thirty original semantic checks pass. Values are bytes:

| Input | Baozi | Assimp |
| --- | ---: | ---: |
| OBJ16384 | 16,105,472 | 26,853,376 |
| Grid128 | 25,231,360 | 38,043,648 |
| GLB32 | 5,226,496 | 3,031,040 |
| F64-neighbor PLY | 4,030,464 | 4,472,832 |
| STL1024 | 4,341,760 | 2,818,048 |

No whole-process memory saving is established. Parsing can set the process peak before
the reduced normal scratch exists, and the selected original grid already has normals.
Actual V scratch replaces C/F transport, but that physical representation fact must
not be relabeled as a measured RSS reduction.

Machine-local original failures, bounded review, source/build identities, all raw
observations, runtime association and successful verification receipts use
`direct-vertex-normals-*` under `target/review/format-depth-execution/` and the matching
private review directory. They remain separate from the prior compact-domain receipts.
