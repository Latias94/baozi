# Plan selected fields from their source descriptors

The previous selected edit walks the primary descriptors to check source
dependencies, walks the proposed output order to plan its counts and text,
and walks that order again to build the pending output. `1c69fc3f` keeps one
source inspection and one writer. The source pass already establishes the
referenced Normal and Tangent fields. The validated Position, Normal and
Tangent order determines generated field positions and counts. The writer
keeps exact capacity admission and the actual topology and payload checks.
Retained metadata still follows the mapped field, including later fields in
the secondary block.

Only authored tangent conventions contribute text to the primary block.
Generated tangents use built-in conventions. Removing or replacing the
selected Tangent retires its whole name block; keeping it retains its original
byte ranges and backing. Custom field names remain in their secondary block.
This removes the selected writer's partial primary-name repacker and its
unused capacity and semantic-byte paths. The private transaction still
holds original backing until the final publication check accepts the edit.

The independent source review checks the three actual writer routes and the
multi-domain Normal and Tangent cases. A projected field can keep more than
one valid domain. An ambiguous replacement still rejects in the original
source inspection. The review corrects a test fixture whose corner order
violated the source TriangleList. The eventual test reads both namespaced
schema names from the original block after a valid projection, as well as
checking removal and replacement. The first nextest attempt also finds a
private test whose fixed five-unit boundary no longer rejects after the
removed output replay. The updated test denies the last actual planning
action based on completed work and verifies the original sealed edit. The
following compile-only attempt exposes a test module's missing import. The
final affected run passes all 1,179 Core/Postprocess tests with six skips and
strict all-feature/all-target Clippy passes for both packages.

The public OBJ1 Prepare call measures the exact numerical result and the
operation evidence from both builds. It returns the same snapshot digest.
Attempted and consumed preparation work both fall from 22 to 20. The actual
geometry reconstruction remains five work items and peak charged live bytes
decrease from 740 to 732. At a fixed work ceiling, the new plan can reach a
later real check where the former redundant action consumed the last unit.
Actual budget refusal, cancellation and original-Scene recovery continue to
run at the existing operation boundaries.

The pinned Assimp smooth-normal process updates the intended mesh array
directly after the normal calculation. Baozi's selected writer similarly
commits only changed fields. The retained work covers the operation's
atomic publication, source metadata remap and checked allocation.
[Assimp normal writer](https://github.com/assimp/assimp/blob/a79ff6bbce54d3e01186a918dc6374ed55317426/code/PostProcessing/GenVertexNormalsProcess.cpp#L104-L227)

The remaining selection storage has two exercised consumers. The producer
can fail after returning a replacement, with its completed work and error
preserved before Core edits start. Profile and the remap report also need
source-to-output indices after the new fields have been written. A source
review considered committing individual pending writes sooner. For a triangle
followed by a polygon under `TriangleLowering::Preserve`, writing the first
row earlier can consume the allowance needed to reach the polygon and replace
its typed topology failure with a budget rejection. This is a source-level
ordering example. The transaction tests exercise callback failure after the
first row and preserved output-dependent metadata. The current table remains
the scratch owner for those duties.
[Callback failure test](../../crates/baozi-core/src/canonical_scene/store/construction/node_scene/edit/transaction/selected/tests.rs)
· [Profile mapping](../../crates/baozi-core/src/canonical_scene/store/construction/node_scene/edit/profile.rs)

## Ordinary performance

Two reversed runs cover 24 affected Prepare and Pipeline paths. The linked
candidate SHA-256 is `2f0af34551082ce790da40471ba2d073875672e440c37e8b0b2fa97975ef9ab8`.
The reference for this change is `6764353a`. Both runs use the original
process, corpus, task boundaries and analytic checks with twenty retained
fresh children per engine and path. The file OBJ16384 Pipeline median
decreases from 3,143.7085 / 3,242.0000 to 3,075.2920 / 3,057.1665 µs. Both
differences clear both IQRs. The same candidate-run Assimp timings are
3,420.3125 / 3,420.5630 µs. This is the only repeated improvement in the
paired subset. There are no repeated regressions under that screen. OBJ1
memory Prepare changes from 27.2495 / 24.7085 to 26.0835 / 27.4995 µs, with
both differences within IQR. The repeated OBJ16384 difference does not price
the removed descriptor actions in isolation.

Two further complete rounds run every original workload on `1c69fc3f`.
Each retains 110 paths with all original output and precision assertions.
Baozi is faster on 56 paths in each round and within 1.2× on 63 and 64 paths.
Ten and nine paths exceed 3×. The six repeated paths are OBJ1 Prepare file
and memory, STL1 Import memory, STL1 Prepare file and memory, and STL1
Extract memory. [Complete timings](2026-11-19-selected-primary-field-lanes.csv)

| Endpoint | Baozi µs, R1 / R2 | Assimp 6.0.6 µs, R1 / R2 | Baozi / Assimp |
| --- | ---: | ---: | ---: |
| OBJ1 Prepare, file | 25.6670 / 25.2710 | 5.3960 / 4.8125 | 4.757 / 5.251 |
| OBJ1 Prepare, memory | 28.2290 / 27.6665 | 4.9165 / 4.8545 | 5.742 / 5.699 |
| STL1 Import, memory | 64.8330 / 61.7710 | 13.6250 / 14.1250 | 4.758 / 4.373 |
| STL1 Prepare, file | 1.1040 / 1.0205 | 0.3125 / 0.2705 | 3.533 / 3.773 |
| STL1 Prepare, memory | 1.0415 / 0.9375 | 0.2500 / 0.2920 | 4.166 / 3.211 |
| STL1 Extract, memory | 1.5000 / 1.6045 | 0.4795 / 0.4375 | 3.128 / 3.667 |
| GLB1 Extract, memory | 2.2290 / 2.2915 | 0.7500 / 0.7915 | 2.972 / 2.895 |
| GLB32 Import, memory | 272.8750 / 270.6250 | 153.1245 / 155.3960 | 1.782 / 1.742 |
| Grid128 Pipeline, memory | 10,240.4375 / 10,121.6245 | 8,594.0830 / 8,552.4790 | 1.192 / 1.183 |
| OBJ16384 Extract, memory | 42.2080 / 42.6455 | 178.5835 / 177.4170 | 0.236 / 0.240 |

The original five whole-child Darwin RSS cases range from 0.583× to 1.608×,
all within 3×. Both original small-input latency gaps still exceed the timing
ceiling. The previous report locates STL1 Import's first code-page use and
OBJ1 Prepare's edit work on `6764353a`.
[Peak RSS bytes](2026-11-19-selected-primary-field-rss.csv) · [Prior qualification and attribution](2026-11-19-binary-admission-and-root-world-queries.md)

## STL1 unchanged Prepare

Two Processor Trace captures use the exact ordinary Baozi and Assimp workers
at the original STL1 memory Prepare endpoint. Both workers exit successfully,
pass the model and precision checks, and have no trace gaps across the timed
call. The original Baozi call exercises the cached topology summary and
returns `Unchanged` with zero discovery and edit work.

| Qualified Prepare function | Instructions | Main text page faults inside the function |
| --- | ---: | ---: |
| Baozi `comparison::prepare_scene` | 368 | 0 |
| Assimp `comparison::Native::prepare` | 1,285 | 0 |

Baozi's start clock precedes the consumer's call to `ValidatedScene::topologies`.
The linked call site at offset `0x19b1c` enters the query at `0x606b4`. The trace
shows an 8,125 ns query interval with 33 instructions and a 7,750 ns Page Cache
Hit on its 16 KiB executable page. This event is inside the public timing
window and precedes entry into `comparison::prepare_scene`. Assimp records no
page fault between its two Prepare clock calls in this capture. The traced
workers report 8,209 ns and 458 ns respectively. The ordinary two-round
medians remain 1.0415 / 0.9375 µs and 0.2500 / 0.2920 µs. The traced fault
identifies one first-use cost for this executable. Its observed duration
cannot be subtracted from the ordinary medians.

Both engines retain their original timing and semantic checks. The Baozi
consumer uses the query to determine surface eligibility for its timed
endpoint. The library also uses the topology facts to decide whether an edit
is required. The library fast path reaches neither the edit ledger nor normal
generation. The comparison deliberately retains the public report lifetime.
[Baozi caller](../../tools/consumers/assets/src/comparison.rs#L214)
· [Assimp caller](../../tools/consumers/assimp/src/main.cpp#L693)

## Source and package qualification

All 607 runtime inputs and 1,084 qualification inputs match `1c69fc3f`.
Workspace nextest passes 3,092 tests with six skips, run
`40f7e92a-7198-4aca-ac18-6bf9502188bf`. All 32 doctests and strict workspace
Clippy across targets and features pass. Assets passes 164 tests with one
skip, Scene passes ten, and direct glTF conformance passes eight with one
skip. The renderer default suite passes 43 tests with 26 explicit-adapter
skips. The fuzz library passes 16 tests and all fuzz binaries check. The
workspace and consumer format checks and the diff check pass.

The offline package run verifies 621 exact Rust members and ten README files
in ten archives. It builds 12 consumer configurations, runs eight independent
format tests, and passes eight archive glTF conformance tests with one
export-only skip. The independent format exercises registration, a typed
option, a nested sidecar, error and cancellation outcomes, and an owned
result. This closes the package evidence for `1c69fc3f`. The timing gate
still has the six repeated failures reported above.

Machine-local receipts use `selected-primary-layout-final-20261119` under
`target/review/format-depth-execution`. Capture receipts and native exports use
`selected-primary-final-endpoints-20261119`.

## glTF replay assessment

The `6764353a` replay has 55 labeled observations across 54 distinct inputs.
Baozi reads all eight official samples, accepts 35 of the 43 observations
with zero Validator errors, and rejects all 12 observations with an error.
Six remaining failures with zero Validator errors describe a capability limit.
Three are camera projections, including two that collapse on conversion to
F32. The other three are a selected texture with no supported image source,
a required animation-pointer extension, and a selected primitive with no
position source. The two `InvalidDocument` results are the unknown core
animation path and a pointer target missing its required payload. Both are
checked against the published target rules as well as the executable Validator.

Assimp's F32 camera reader returns identical near and far planes on the
collapsed-depth fixture. The fixed Assimp animation decoder returns a core
channel for an unrecognized target path. These outputs show why acceptance
counts alone cannot establish that the authored meaning survives loading.
The Baozi regression suite keeps the typed capability result for a valid
representation the public API cannot retain.
[Three-way replay](2026-11-19-binary-admission-and-root-world-queries.md#format-and-extension-acceptance)
· [Camera and animation observations](2026-11-19-repair-revalidation-results.md#gltf-camera-and-animation-boundaries)
