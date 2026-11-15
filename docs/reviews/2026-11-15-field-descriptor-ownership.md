# Share unrelated declarations across spatial field edits

A fixed three-vertex Normal edit still reconstructed every unrelated custom-field descriptor
after [numerical and name sharing](2026-11-15-primitive-name-ownership.md). The same public
operation with 8,192 custom fields required 57,374 actions and 1,573,948 invocation-owned bytes
to publish nine new F32 scalars. Separate descriptor ownership removes that coupling: current
observations require 31 actions and 1,400 bytes for every measured field count. Subsequent
complete calls fall from 558.334/567.042 to 14.667/11.250 us in the two paired rounds.

This is a common Core/authoring/postprocess repair, exposed by glTF application attributes.
It is retained for its practical ownership and extension behavior. It is not a general
ordinary-latency win: a repeated large-OBJ extraction regression remains, and current complete
timing has six paths above 3x in both rounds. The parent goal remains active and unfinished.

## Replace the physical ownership boundary

Fresh construction already checks semantic/domain order. Position, Normal and Tangent form a
bounded prefix: one Position, three legal Normal domains and two Tangent domains. Keep that
block directly in the primitive; give its remaining sorted declarations a separate optional
immutable owner. Each block resolves text against its own existing immutable text owner.
Empty secondary blocks and empty text have no new owner. No override, old primitive, ancestor
chain, flattened destination mirror, field-presence proof or precision cache is retained.

A Normal/Tangent edit without topology origins rebuilds only the bounded prefix and shares the
remaining block once. Planning, capacity and retention-work calculations also bypass that
unchanged block. Actual Corner/Face projection still discovers and reconstructs affected fields,
including sparse defaults and explicit presence. Vertex-only secondary blocks survive topology
lowering unchanged. Space uses the same owners and projects secondary Corner fields only when
winding changes them; triangle Face order is preserved. Rebuilt blocks share unchanged text.
Removing a namespaced Tangent compacts its primary text without moving unrelated custom text.

The private two-slice borrowed view preserves complete canonical iteration and total-local IDs.
Public exact-key lookup searches the already checked order, with P/N/T restricted to primary.
It does not read custom text for an unrelated built-in key or inspect numerical payloads while
searching. The Prepare lean and formal paths stop at the spatial prefix; requested UV and
SmoothingGroup reads use exact lookup only when needed. Core checks original spatial precision,
the requested UV and actual morph dependencies. Multiple-field and dependency rejections remain.
Metadata and source-origin lookup still use current generation-qualified, total-local coordinates.

Fresh authoring admits each real shared header and backing before allocation. Its two block writes
share original ordering/inference state and retain global source diagnostic indices. Attribute
order, duplicate keys, declaration/schema/cardinality, source errors and finite values remain
checked in original source write order. Canonical bytes count actual data headers, including a
nonempty secondary block and each nonempty text Vec; physical attribution is excluded from that
semantic measure. The new secondary owner is an explicit fresh-import cost, not a free cache.

Assimp 6.0.6 supplies the useful ownership precedent. Its mesh has independent Position, Normal,
Tangent and UV slots (`repo-ref/assimp/include/assimp/mesh.h:667`). Smooth Normal generation
installs its Normal result without rebuilding unrelated fields
(`code/PostProcessing/GenVertexNormalsProcess.cpp:226`); Tangent generation binds Normal and
the selected UV (`CalcTangentsProcess.cpp:121`). Face-normal vertex splitting really copies
other affected vertex fields (`GenFaceNormalsProcess.cpp:222`). Baozi retains its independent
source domains, precision, cancellation, budget and failure-preserving transaction; Assimp's
destructive replacement/error ownership is not adopted. Assimp does not retain the same 8,192
custom fields, so no equivalent-task Assimp ratio is invented for this scaling observation.

## Complete-call scaling

Reference is `5deae527`, independently matched against all 605 original ordinary source inputs.
The unchanged private caller and original GLBs use one implicit triangle, three Position tuples,
M unrelated custom scalar fields and twelve source scalars. It generates nine F32 Normal scalars.
The existing explicit 16,384-stream resource overlay remains; library defaults do not change.

Two rounds reverse source and case order. Each source/case/round has three fresh children;
each child imports eight fresh Scenes and performs eight complete public operations. First calls
remain separate; subsequent values are the median of seven calls per child, then three children.
All **384 operations** check literal names/values, unchanged numerical addresses, topology,
generated +Z bits and actual generations/reports. Import, checks and final destruction remain
outside the operation clock. No agent, build, test or competing sampler overlaps collection.
The [384-row export](2026-11-15-field-descriptor-ownership-scale.csv) retains every operation.

Subsequent complete-call medians, us, R1/R2; actions and invocation-owned bytes are exact observed
values for both rounds:

| Custom fields | Reference | Independent declarations | Actions, before → after | Peak bytes, before → after |
| ---: | ---: | ---: | ---: | ---: |
| 0 | 3.542 / 3.333 | 4.083 / 3.666 | 30 → 31 | 1,368 → 1,400 |
| 32 | 5.750 / 4.750 | 3.750 / 3.458 | 254 → 31 | 7,228 → 1,400 |
| 512 | 36.500 / 35.292 | 4.208 / 3.667 | 3,614 → 31 | 99,388 → 1,400 |
| 8,192 | 558.334 / 567.042 | 14.667 / 11.250 | 57,374 → 31 | 1,573,948 → 1,400 |

Staging becomes 748 B from 732 B. First M8192 calls are 644.125/613.750 → 41.375/43.584 us;
first M0 calls are 21.291/22.083 → 39.583/31.084 us. These small-case costs remain visible.
Constant measured actions/storage do not establish identical latency for all M: source state,
ordered lookup and the remaining execution still exist. The M8192 residual is not assigned a
new speculative cause or used to claim a universal constant-time edit.

## Ordinary comparison and the retained cost

Two reversed original eight-case/four-stage memory comparisons retain twenty fresh children
after three excluded children per lane/variant/round. Include Extract because borrowed readers
changed. All semantic/precision checks pass. The
[64-row export](2026-11-15-field-descriptor-ownership-memory.csv) keeps absolute medians/IQRs
and contemporary Assimp results. There are **zero repeated gains and one repeated regression**
under the existing conservative both-endpoint-IQR rule:

| OBJ16384 memory Extract, us | R1 | R2 |
| --- | ---: | ---: |
| Reference Baozi | 42.4165 | 44.2290 |
| Independent declarations Baozi | 53.8535 | 53.0625 |
| Contemporary Assimp with candidate | 187.3960 | 183.8750 |

An independent bounded reader confirms identical consumer sources/configuration, three Vertex
DenseF32 Position/Normal tuples, 49,152 explicit indices and all 80 retained output observations.
The single added Import measurement action occurs before Extract's clock. Linked Extract bodies
are both 6,816 B; the copying loops have no added field query/traversal, with external constant
relocations differing. Static code agreement alone does not explain elapsed cost.

Observe the unchanged binaries with the established external clock/getrusage mechanism. Actual
linked start/end/parent sites pass a separate two-child calibration; there is no executable
rebuild, output priming or relocated clock. Two rounds reverse three OBJ cases and alternate
sources per child, excluding three and retaining twenty children per source/case/round. All
**276 complete observations** pass the original analytical checks. Observer work remains inside
the reported wall interval; these timings are diagnostic, with no subtraction or ordinary gain
claim. The [84-row counter export](2026-11-15-field-descriptor-ownership-extract-cpu.csv) retains
medians/IQRs. For OBJ16384:

| Diagnostic, R1/R2 | Reference | Independent declarations |
| --- | ---: | ---: |
| Wall, us | 39.1250 / 38.3755 | 48.3330 / 49.3335 |
| User CPU, us | 39 / 38 | 48 / 49 |
| System CPU, us | 1 / 1 | 1 / 1.5 |
| Minor faults | 0 / 0 | 0 / 0 |

Major-fault and context-switch medians are zero. The cost is reproduced in user execution,
not explained by page faults, extra numerical copies, input drift or syscall time. Its specific
execution cause remains unresolved; no layout sweep, alignment patch or warming is selected.
Retain the descriptor boundary because it removes an actual extension-cost coupling while the
ordinary extraction remains substantially faster than its contemporary Assimp task. This is an
explicit measured tradeoff, not a claim that an unexplained regression has been fixed.

## Qualification and current full comparison

Workspace all-feature nextest passes **2,890 tests/six existing skips**, all 29 doctests and
strict all-target/all-feature workspace Clippy/fmt. Assets passes 145/one skip, independent
Scene ten and fuzz library sixteen; all fuzz binaries check. Both independent consumers pass
strict lint. Ten actual archives match **441 exact Rust members**; twelve feature configurations
build and execute, extracted independent format passes eight tests, and glTF conformance eight
with one existing skip. All **937 frozen source/manifest inputs** still match.

The independent public repeated-edit regression first exposes actual count/peak growth from
4 to128 custom fields after shortened PP scans: 51 → 671 actions and 1,852 →25,660 B. Its first
expanded fixture incorrectly assumes numeric name order; sorting canonical names corrects that
fixture before this real resource-growth failure is recorded. The final test keeps literal names/values,
unchanged numerical addresses and generations while count and name length no longer change edit
resources. Internal repeated-edit and named-Tangent tests verify real secondary backing sharing
after old owners/report facts drop. Sparse projections, simultaneous domains and Face Normal
Space conversion remain covered.

The initial full test build exposes 35 stale private one-slice/name interfaces and temporary
view borrows. Migrate their actual backing and source-lifetime assertions. The next full related
run exposes two exact action-prefix expectations: fresh measurement now inspects its owner range,
and lean Tangent discovery stops before the old full-scan end action. Preserve the exact budget
denial, original error chain, original Scene and pre-output storage-bound assertions. v34 describes
the actual removed discovery/descriptor/name actions; no compatibility work is fabricated.
Both bounded independent source reviews find zero additional confirmed defects; they do not
substitute for executed behavior or measured performance.

Both original **14-case/110-path** rounds pass every semantic/precision oracle. There are
41/43 paths above 1.2x and six above 3x in each round. The
[220-row export](2026-11-15-field-descriptor-ownership-complete.csv) retains every absolute
median/IQR and ratio. Current memory timings, us:

| Endpoint | Baozi R1/R2 | Assimp 6.0.6 R1/R2 |
| --- | ---: | ---: |
| OBJ1 Prepare | 38.7920 / 38.1255 | 5.8125 / 5.4790 |
| STL1 Import | 84.4795 / 80.1875 | 16.3535 / 15.6875 |
| STL1 Extract | 1.3540 / 1.9795 | 0.4375 / 0.6250 |
| STL1 Pipeline | 132.0420 / 153.2290 | 38.4165 / 40.0205 |
| PLY1 Extract | 1.5620 / 1.4375 | 0.4375 / 0.4590 |
| Grid128 Pipeline | 10786.8960 / 10685.4795 | 8727.6250 / 8708.1255 |
| GLB32 Import | 351.2920 / 332.1870 | 159.6250 / 163.0420 |

OBJ1 file Prepare is the sixth >3x identity: 38.8335/39.9375 versus5.5625/5.6045 us.
STL1/PLY1 Extract cross 3x in this full campaign; the paired ordinary study establishes no
repeated STL1 Extract regression beyond both IQRs, and does not include PLY1. Do not infer a
causal source regression by subtracting separate historical full-report medians.

All five prescribed same-method Darwin whole-child RSS ratios are below3x. MiB medians:

| Case | Baozi | Assimp |
| --- | ---: | ---: |
| OBJ16384 | 15.250000 | 25.625000 |
| Grid128 | 24.515625 | 36.281250 |
| GLB32 | 4.937500 | 2.906250 |
| F64 PLY | 3.843750 | 4.265625 |
| STL1024 | 3.906250 | 2.687500 |

The [five-row export](2026-11-15-field-descriptor-ownership-rss.csv) retains byte medians/IQRs.
These are current absolute observations, not paired old/new RSS attribution. New nonempty
secondary headers are physically admitted and counted; the edit's smaller peak does not imply
that every import has fewer allocations or a lower process peak.

Machine-local `field-descriptor-ownership-20261115-*` retains source/build identities, original
red and successful receipts, all scaling/ordinary/full/RSS children, linked instruction windows,
counter calibration and all276 diagnostic children. Ordinary candidate SHA-256 is
`48117a55ba44229e994faa9d22ee6e08cd11628438bd6cfdf3d0f076686654c5`; scaling candidate is
`842439a92f704ab25811cc0d2d342368539cff7eefd106df9afd91559993d8ff`. The ordinary file grows
5,778,976 →5,836,112 B; file growth alone does not price executed code. No push, package release
or PR is part of this qualification. The original small-first-use execution difference and the
specific large-OBJ extraction regression remain the next causal questions.
