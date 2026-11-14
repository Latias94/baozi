# Binary STL through the existing numerical source interface

Binary STL now exposes its checked 50-byte records through the existing bounded
`GeometryValueSource<f32>` interface. It no longer constructs complete decoded
Position, Face Normal or optional Face Color transport vectors before Core writes
the retained fields. The one-element parsed-mesh vector and copied binary mesh name
are also removed. ASCII retains the arrays required by its forward text parser;
its now-unused color, material fallback and `ParsedStl` wrapper are deleted.
The private parser-array shape replay is also deleted: ASCII's facet state machine
already establishes three vertices and one normal per facet, while binary counts
come from exact records. Final Core field cardinality remains checked.

This is a format implementation change using a shared interface already exercised
by glTF and the independent external binary format. It adds no public interface,
allocation-transfer protocol, registry or validation certificate. The established
Core reader still uses bounded 32-scalar stack chunks before the final checked
write. This is not a zero-copy claim: it removes full-model temporary backing,
not every scalar copy.

## What the current evidence establishes

The performance investigation has found several concrete causes, with different
scopes. A count of calls or allocations alone is not a measurement of removable time.

| Finding | Scope | Evidence and limit |
| --- | --- | --- |
| Per-scalar finite-writer control dominated persistent STL1024 execution | Shared construction | [CPU attribution](2026-11-14-current-float-writer-cpu.md) finds 64.31% / 63.47% of sampled warm execution in the writer. [Bounded writes](2026-11-14-bounded-float-writes.md) reduce complete subsequent imports from 35.927 / 36.354 us to 16.625 / 16.6145 us. This is a retained, measured change. |
| Uniform indexed Smooth repeated Corner transport and grouping despite actual vertex identity | Shared Postprocess algorithm | [Direct vertex accumulation](2026-11-14-direct-vertex-normals.md) removes the C temporary normals, F face cache and ordering passes. Matched OBJ16384 memory preparation changes from 677.1045 / 682.0625 us to 597.083 / 592.8955 us. This is a retained, measured change. |
| First import executes a broad fixed construction path | Shared startup/construction | [Small-import attribution](2026-11-14-current-small-import-causes.md) measures STL1 first/third imports at 93.374 / 18.230 us. Executable-page intervention removes most observed first-import faults. These are diagnostic subsequent-use and intervention observations, not a product speedup or permission to move warming outside the clock. |
| Fixed construction still requests real allocations for a tiny Scene | Shared construction plus format descriptors | The same attribution version requests 33 allocations inside STL1 materialization on both first and subsequent imports. Its remaining relations take 2.812 us on the first import; the whole 42.020-us materialization is not one central-validation pass. These older source-specific counts are not asserted as new counts for this candidate. |
| Binary STL stages already encoded values in whole-model numeric arrays | STL-specific ingress | The source audit identifies 48F bytes of temporary Position/Normal backing for F uncolored facets. This change removes that backing, but the ordinary comparisons below establish no repeated latency gain. It is not the principal explanation of the tiny-import gap. |

The [isolated factory-quota experiment](2026-11-14-actual-factory-actions-experiment.md)
also produced no repeated ordinary gain and was restored. Neither that result nor
the allocation counts establishes that deleting the account, ledger or all final
validation would close the gap. The remaining fixed construction and first-use
costs are not yet fully priced by responsibility.

## Actual behavior and deleted work

Exact binary length, nonempty geometry and representable vertex counts still
qualify the record view before numerical reads. Metadata admissions remain bounded
by 256 facets. The optional color field declares its complete logical cardinality;
color composition now runs inside the real Core source callbacks. The deleted
parser composition loop has no replacement compatibility work charge.

Sources preserve little-endian F32 bits, original field order and scalar coordinates.
Finite checks remain in the final writer. Face Normal/Color domains, Materialise
and VisCAM channel order, object fallback alpha, neutral material composition and
source ordinal zero remain. Core retains the final fields independently of the
input bytes and plan. No partially read field claims `DraftBuilt`.

The existing cancellation tests now cancel inside actual numerical source reads,
including tiny inputs and each of the three fields. They retain precise Signal
cause, the completed selection stage, zero publication, released storage, the
original retained Scene and fresh-control reuse of the same plan. Geometry-cap
rejections precede all numerical source reads.

A bounded read-only review finds no P1/P2 defect. Its two public-test gaps are
closed: competing nonfinite values preserve Position-before-Normal priority across
read blocks, and twelve distinct facets preserve all Position/Normal bits plus
later color fallback alpha across every field's read frontier.

## Matched ordinary comparison

The reference is the accepted direct-vertex runtime
`09d59b28da1f0b0790902b1e4360e30400f51dbd0cf2ab1dd8aecce54b6516b9`.
The candidate is
`5f8cd49dc9a80b3afff378f6bedc4eab48caab8a199806ff0a8b4278dddf64b9`,
6,090,448 bytes. Both use Rust 1.95, O3, ThinLTO, one codegen unit, System
allocation and unwinding. Frozen release inputs are checked before and after
build and collection. The comparison runs serially with normal build threads.

Two reversed-order rounds cover the original STL1/1024 Import, Prepare, Extract
and Pipeline memory endpoints: eight paths, twenty retained fresh children per
engine/path after three excluded children. Pinned Assimp 6.0.6 F32/F64 probes and
all original analytic/precision checks remain unchanged. The
[paired export](2026-11-14-binary-stl-sources-lanes.csv) preserves both IQRs.

Microseconds, round one / round two:

| Memory endpoint | Reference | Candidate | Assimp in candidate run |
| --- | ---: | ---: | ---: |
| STL1 import | 96.208 / 88.542 | 85.208 / 87.0415 | 14.5005 / 14.271 |
| STL1 pipeline | 128.604 / 139.2715 | 129.875 / 135.7915 | 35.000 / 37.000 |
| STL1024 import | 94.8125 / 105.771 | 100.7915 / 104.0005 | 37.875 / 37.875 |
| STL1024 pipeline | 156.7295 / 167.479 | 156.8955 / 159.4585 | 82.729 / 83.6875 |

All semantic and precision checks pass. Zero gains and zero regressions separate
both variants' IQRs in both rounds. Keep the removal of redundant full-model
transport and reuse of the shared source interface as a design simplification;
do not describe its nominal timing differences as a qualified latency improvement
or its smaller temporary payload as measured whole-process RSS savings.

## Current complete checkpoint

The same frozen candidate completes two original fourteen-case, 110-path rounds,
including both IO modes and the original F64 comparisons. Every retained child
passes the maintained analytic/precision checks. The
[220-row export](2026-11-14-binary-stl-sources-complete-lanes.csv) retains all medians
and IQRs. These checkpoint ratios are not matched source-treatment gains over the
preceding complete report.

Microseconds, round one / round two:

| Memory endpoint | Baozi | Assimp |
| --- | ---: | ---: |
| STL1 import | 95.375 / 89.6665 | 16.6665 / 16.250 |
| STL1024 import | 130.2505 / 125.5835 | 42.5625 / 43.083 |
| OBJ1 prepare | 42.7705 / 42.4585 | 4.563 / 4.688 |
| OBJ16384 prepare | 573.500 / 571.979 | 514.1245 / 500.667 |
| OBJ16384 pipeline | 3147.4585 / 3146.0625 | 3244.3125 / 3268.500 |
| Grid128 import | 11056.0205 / 10948.771 | 7563.4375 / 7421.7295 |
| GLB32 pipeline | 394.7085 / 388.6875 | 187.354 / 181.9585 |

Forty identities remain above 1.2 in both rounds; sixteen remain above three. The
latter identities are the same small extraction, OBJ1 preparation and STL1 memory
import/pipeline paths as before. STL1024 memory import exceeds three in only the
first round. The overall goal remains open.

Five separate Darwin whole-child peak-RSS cases also complete with the established
method. MiB below are medians, not ledger charges or output capacities:

| Case | Baozi MiB | Assimp MiB |
| --- | ---: | ---: |
| OBJ16384 | 15.359375 | 25.625 |
| Grid128 | 24.0625 | 36.265625 |
| GLB32 | 4.984375 | 2.90625 |
| F64 neighboring PLY | 3.84375 | 4.265625 |
| STL1024 | 4.03125 | 2.6875 |

This establishes current whole-child observations, not a memory reduction caused
by this treatment.

## Qualification and continuation

| Current-source check | Result |
| --- | --- |
| STL all-feature nextest | 82 passed |
| Facade all-feature nextest | 79 passed |
| Assets all-feature nextest | 145 passed, one existing skip |
| Independent Scene consumer, all four builtins enabled | 9 passed |
| Fuzz-library tests | 16 passed |
| Strict STL all-target/all-feature Clippy, Rust 1.95 and 1.100 | Passed |
| Workspace formatting and diff whitespace | Passed |

The initial compile exposes a real integration mistake: the descriptor is not
`Clone`. Recreate it from the borrowed source with `once_with`; do not add an
unneeded Core trait implementation. All later checks above run after that fix
and the ASCII cleanup. The STL doc-test command also passes with zero doc tests.
Earlier complete workspace, archive and conformance receipts remain historical;
they are not relabeled as runs of this format-only change.

Machine-local evidence under `target/review/format-depth-execution/` uses the
`binary-stl-sources` prefix: source hashes and patch, Cargo artifact identity,
initial red and later green tests, strict lint, paired reports, complete reports,
RSS and the serial downstream-verification receipt.

The next locating question is the actual fixed construction work, including the
growable authoring/profile directories still used for a guaranteed one-mesh binary
document. Compare real executed allocations and responsibility before selecting
another change. Shared final-field construction, format-specific encoded ingress
and application extraction are separate scopes. Do not repeat closed quota,
owner-layout or warming experiments, and do not invent a transfer framework for
bytes that can already use the existing source interface.
