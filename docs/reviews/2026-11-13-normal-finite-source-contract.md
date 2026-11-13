# Remove the normal kernel's repeated F32 finite pass

Normal generation now consumes the finite, width-faithful positions already established by
Core's immutable storage. It removes the whole-logical-domain F32 finite scan. F64 still scans
every logical position to compute one primitive-wide magnitude scale. This is a common
postprocess change; no OBJ or model-specific path is added.

The original two-round 110-path algorithm comparison has zero repeated gains or regressions.
A separate analytic grid with missing normals exercises the removed work at a useful scale.
For the final v20 executable, Grid128 preparation decreases from **3.022 / 3.025 ms to
2.883 / 2.900 ms**, by **4.60% / 4.11%**, beyond both variants' IQRs in both rounds.
Contemporary Assimp 6.0.6 takes **5.848 / 5.851 ms**.
This additional workload does not replace the fixed matrix, whose 17 repeated paths above 3x
remain unresolved.

## Actual source contract and deletion

`PositionSource` and the normal kernel are crate-internal. Their sole production implementation
is `BoundPositions`, created from a Position attribute in an immutable `ValidatedScene`. Core's
`FiniteScalarPool` checks dense floats, sparse explicit floats and sparse defaults at their
actual mutation boundaries, exposing only immutable slices. There is no public raw-slice normal
kernel or unchecked constructor supplying this production binding. The slice implementations
and counted wrappers are test-only.

The private contract now requires a fixed valid three-lane logical domain of finite values,
with accurate width/layout and exact F32-to-F64 widening for the narrow path. Test adapters obey
that same contract. For F32, the deleted pass performed no magnitude computation: it reread every
logical tuple solely to repeat the finite check, including sparse lookups for unused vertices.
Finite F32 products are exactly representable within F64's exponent range; the existing
six-product determinant and its operation order retain their prerequisite.

F64's scan computes something new. An unreferenced large logical value or an implicit sparse
default can change the common scale and the representability of referenced coordinates. The
scan therefore keeps its original logical/component order, chunk bounds and control costs.
`PositionValidate` becomes `PositionMagnitude`, emitted only by that F64 route, followed by the
same `PrimitiveScale` action. Core's complete source-before-projection qualification remains:
discarded source values cannot later be checked from the retained attribute.

Selector bounds, checked tuple access, bounded sparse search, exact scaling, face numerical
checks, smooth accumulation, normalization and output rounding remain at their use sites.
No trusted flag, proof token, alternate kernel, compatibility validator, dummy charge or extra
checkpoint is introduced. Existing source and output ownership remain unchanged.

Removing the publicly named `NormalIssue::NonFinitePosition` is an authorized pre-release
breaking change. The kernel variant and mapping are deleted too. Real nonfinite authoring or
import input still fails at Core's writer before the normal operation can bind it. The removed
kernel spelling described no supported production input path.

The public work-action contract advances to `typed-scene-preparation-actions/v20`, with semantic
catalog revision 2 unchanged. The manual kernel diagnostic advances to `bounded-normal-actions/v4`;
its JSON structure keeps its existing schema. Public consumers and literal assertions move to the
new vocabulary together. No historical counts or compatibility alias are retained.

## Actual work and precision verification

For V F32 positions, the deleted pass removes V tuple reads and `ceil(V/64)` dense or
`ceil(V/7)` sparse actions. Remaining action costs, chunk bounds and the real 256-credit
cancellation frontier remain. The existing literal qualification assertions migrate to actual
surviving work: dense Flat/Smooth/hard-group totals become 2/20/22; sparse Flat becomes 2;
66-face Flat before-face/complete prefixes become 7/11; 90-face Smooth before-order/complete
prefixes become 25/66. Denied Begin still prevents its body, normal returns still Complete,
unwind fabricates no Complete, and a failing Complete control callback retains precedence.

Exact destination prefixes `0/63/126/129`, untouched sentinel tails, detailed Attempted/Consumed
ledger causes, scratch release, unchanged source generation/import identity and zero publication
on failure remain asserted. Two tests for unsupported raw nonfinite kernel inputs are removed.
One public precision test is added through the existing real importer/Scene fixture: a triangle
at `2^-500` first succeeds, while an unused finite MAX row or unused sparse MAX default makes it
return exact `ScalingUnderflow` at the original referenced coordinate, for both Flat and Smooth.
That test protects the F64 computation that must remain.

The initial corrected source passes **1,047 Core/Postprocess tests**, with six existing skips,
and strict all-target/all-feature Clippy for both crates. No production correction or weakened
assertion is needed after that run. A bounded actual-five-file static review finds no P1/P2 or
actionable P3. It verifies source authority, all-logical F64 scale, original output precision,
action lifecycle and the literal budget/cancellation changes; it does not claim execution.

## Ordinary comparisons

Reference runtime is `97054af`, binary SHA-256
`7855097ea2c217b80094c0d0f534a7ae2d0dd0da62d5db2aa65d6417e0f97efb`.
The measured algorithm candidate, before the subsequent work-contract label synchronization, is
`64814d93e69e03452b16d3e6fa727eb86aaa69977b42d2290281cdd35bf289e0`.
Both use the same main source path, Rust 1.95/O3/ThinLTO/one codegen unit/System/unwind, without
instrumentation, priming, changed clocks or omitted output. Each lane retains twenty fresh
children per engine after three excluded warmups. Variant order reverses in round two. Cargo,
tests, profilers and other collectors do not overlap collection. Assimp 6.0.6 controls retain
their pinned source and separate F64 PLY build. All analytic/precision observations pass.

The [220 fixed-matrix paired observations](2026-11-13-normal-finite-source-contract-lanes.csv)
contain zero repeated gains or regressions beyond both endpoint IQRs. For OBJ1 memory preparation,
Baozi changes 49.646 / 50.521 us to 49.146 / 49.479 us; contemporary Assimp is 5.167 / 4.812 us.
The repeated-16,384-face OBJ fixture has only three positions, so this cut removes one action
there; it does not explain its approximately 1.1-ms preparation or the small first-call gap.
Candidate ratios exceed 1.2 on 55 / 55 paths and exceed 3 on 17 / 17. The original timing goal
and the 1.2 aspiration remain open.

The original Grid32/Grid128 cases already contain normals and do not exercise this normal
generation pass. A separate derivative corpus removes only their normal declarations and face
normal selectors, retaining vertex/UV selectors, winding, smoothing group, area, bounds, draw,
tuple and placement expectations. Both engines must actually generate normals. Original and
derived file hashes and the transformation are recorded locally; the original 14-case corpus
is unchanged. Four extra memory preparation/pipeline paths use the same paired collection method.
The final v20 executable is SHA-256
`32423c223480883fbea95ec1c1d24fc0db5cc31d50aecacfcf123eb3463a7928`. The
[eight additional observations](2026-11-13-normal-finite-source-normal-grid-lanes.csv) compare
that actual binary against the same `97054af` reference, showing one repeated gain and zero
repeated regressions. Microseconds, round one / round two:

| Derived workload / endpoint | Reference Baozi | Candidate Baozi | Candidate IQR | Contemporary Assimp |
| --- | ---: | ---: | ---: | ---: |
| Grid32 prepare | 230.063 / 231.292 | 222.146 / 220.146 | 12.261 / 12.532 | 273.834 / 276.626 |
| Grid32 pipeline | 1,052.042 / 1,065.355 | 1,046.251 / 1,037.833 | 71.615 / 65.313 | 1,456.708 / 1,518.479 |
| Grid128 prepare | 3,021.875 / 3,024.730 | 2,883.000 / 2,900.459 | 34.584 / 53.406 | 5,848.229 / 5,851.125 |
| Grid128 pipeline | 12,800.458 / 12,900.480 | 12,658.958 / 12,686.458 | 560.709 / 181.063 | 13,607.167 / 13,481.938 |

Grid128 preparation reductions are 138.875 / 124.271 us, versus maximum endpoint IQRs
52.843 / 53.406 us. Its pipeline reduction separates only in round two, so no repeated pipeline
gain is claimed. The earlier pre-label binary's separate four-path comparison also has one
repeated gain, 3.62% / 4.05% for Grid128 preparation; its raw reports remain retained without
being relabeled. General smoothing contracts still differ between the libraries; the
planar output observations agree for this task. These four paths do not qualify the other 110.

Five separate whole-child Darwin pipeline/memory observations use three fresh children per
engine and zero warmups; they include setup, final output and destruction:

| Input | Baozi median bytes | Assimp median bytes | Ratio |
| --- | ---: | ---: | ---: |
| OBJ16384 | 16,203,776 | 26,869,760 | 0.6030 |
| Grid128 | 25,296,896 | 38,043,648 | 0.6649 |
| GLB32 | 5,324,800 | 3,031,040 | 1.7568 |
| PLY F64 neighbors | 4,063,232 | 4,456,448 | 0.9118 |
| STL1024 | 4,341,760 | 2,818,048 | 1.5407 |

These are whole-process observations of that algorithm source, not a paired heap-saving claim.

The complete frozen algorithm source passes 2,870 workspace tests with six existing skips,
29 doctests, 145 assets tests with one existing skip, nine independent Scene tests, 16 fuzz-library
tests and all fuzz-binary checks. Strict all-target/all-feature workspace Clippy on 1.95, stable
1.100 library Clippy and its nine Scene tests, and formatting pass. Ten actual archives contain
all 617 matching frozen Rust source members. All twelve packaged feature consumers, eight external
format cases and eight glTF conformance cases pass, with the same one export-only skip.

The later metadata-only synchronization changes the version strings, their existing assertions
and current documentation. It leaves all five algorithm/test files above byte-identical to the
qualified inputs. Eight targeted Postprocess contracts, three affected assets workflows and all
nine Scene cases pass with the v20 label, as do strict stable all-target/all-feature Postprocess
Clippy and formatting. These checks are recorded separately; the earlier binary, 110-path results
and RSS are not relabeled as a new binary measurement. Only the four affected derived-grid
paths are resampled for the final executable. Machine-local
`normal-finite-source-contract-*` artifacts under
`target/review/format-depth-execution/` retain exact source inputs, build identities, complete
reports, derived-corpus hashes, checks and RSS. The necessity report, bounded static review and
original four-file draft remain under `.git/baozi-review/format-depth-execution/`.

The subsequent shared-owner qualification exposes one missed final-label consumer: the fuzz
lifecycle driver still requires v19, so seven of sixteen real fuzz tests fail on v20. The original
metadata search covered crate and standalone consumers but omitted `fuzz`; the follow-up updates
that exact assertion and the two current guide/onboarding labels. The failing run remains in
`direct-shared-allocation-fuzz-lib-1.log`. All sixteen fuzz-library tests, strict all-target/all-feature
fuzz Clippy and formatting pass in the separate `normal-v20-fuzz-followup-verification.json` receipt.
No numerical/control assertion or production runtime is changed by this follow-up.
