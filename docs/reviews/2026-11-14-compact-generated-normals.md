# Retain generated normals in their actual vertex domain

Eligible Smooth generation now retains one Normal per logical vertex instead of repeating it
at every Corner. The ordinary two-round comparison establishes a roughly 16% preparation
improvement on the repeated 16,384-face OBJ, accompanied by a 4–5 us extraction regression.
The complete pipeline's nominal improvement does not separate beyond both endpoint IQRs in
both rounds. Small-model preparation remains unresolved.

## Shared representation defect

The kernel already accumulates stable `(vertex, smoothing group, hard face)` buckets, then
previously expanded each completed normal back to every Corner. Core checked and copied that
expanded field again. For the existing repeated OBJ fixture, V = 3 and C = 49,152: the old final
F32 Normal value payload occupied 589,824 bytes; its equivalent Vertex payload occupies 36 bytes.
This is a common Postprocess/Core responsibility, with no OBJ-specific optimization branch.

The existing indexed histogram establishes coverage during its existing prefix pass. Indexed
Smooth inputs use Vertex output only with full logical-vertex coverage, V < C, and absent or
uniformly nonzero smoothing groups. Flat, hard-edge, mixed-group, unused-vertex and other
inputs keep their Corner representation. There is no new full input scan, proof object,
coordinate welding, tolerance change or trusted-input mode.

The kernel returns the actual generated domain. Generated Tangents borrow the whole generated
field and sample Vertex normals through their projected vertex index; generated Corner reads
still use the output Corner. Core checks the corresponding V/C cardinality locally and retains
the same domain. Source Normal replacement, F64 dependencies, source-origin removal, surviving
metadata and topology origins remain independent of the new field domain.

Assimp 6.0.6's `GenVertexNormalsProcess` allocates its Normal arrays by `mNumVertices`, replacing
the affected array separately. Baozi adopts that representation principle where its actual
vertex identities and smoothing rules permit it. Assimp's spatial welding and destructive
mutation do not replace Baozi's source identity or failed-edit preservation contract.

The first implementation still admits and initializes C scratch rows. Truncating the successful
logical output to V does not shrink that capacity or refund its physical charge. Final retained
field size is therefore not a whole-process RSS saving. Stable accumulation, robust face
determinants, full-logical-domain F64 scaling, rounding and error coordinates are unchanged.

## Ordinary affected-path comparison

Reference is `b51f327`'s qualified runtime, SHA-256
`c5e2f380b3eb28113d2506506479b4f083fa1035b492f2ca6d47dfa96f3a4309`.
Candidate SHA-256 is
`06a78e37c14cf32566c6dba108fe6bc925b31e313b8ab4507383443d35747f82`.
Both use Rust 1.95, O3, ThinLTO, one codegen unit, System and unwind. Source inputs are frozen
before and after building and collection. No allocator instrumentation, prewarming, omitted
service, changed clock or repeated-call substitution is used.

Four original inputs cover Prepare, Extract and Pipeline in file and memory modes: 24 paths.
Each engine/path retains 20 fresh children after three excluded children. Two rounds reverse
reference/candidate order; pinned Assimp F32/F64 controls and every original analytic/precision
check remain. Builds, tests and collection execute serially. The
[48-row export](2026-11-14-compact-generated-normals-lanes.csv) includes all medians, IQRs,
contemporaneous controls and deltas.

Memory-input medians, microseconds, round one / round two:

| Input / endpoint | Before | After | Assimp in candidate run |
| --- | ---: | ---: | ---: |
| OBJ1 prepare | 47.396 / 47.0415 | 43.875 / 44.5835 | 5.271 / 4.9375 |
| OBJ1024 prepare | 98.479 / 98.625 | 87.354 / 88.604 | 43.5205 / 43.5625 |
| OBJ16384 prepare | 794.250 / 798.354 | 667.812 / 671.8955 | 533.7915 / 533.125 |
| OBJ16384 extract | 37.312 / 38.1455 | 42.1045 / 42.208 | 177.771 / 177.396 |
| OBJ16384 pipeline | 3461.9585 / 3474.896 | 3389.6875 / 3378.250 | 3358.2505 / 3341.250 |
| GLB32 pipeline | 417.813 / 438.1255 | 401.0625 / 405.8125 | 195.6045 / 196.7085 |

Only OBJ16384 preparation separates as a gain in both rounds, in both IO modes. Decreases are
15.919% / 15.840% in memory mode; the resulting contemporaneous Assimp ratios are
1.251 / 1.260. Only OBJ16384 extraction separates as a regression in both rounds, also in both
IO modes. The consumer now gathers its expanded application Normal buffer through indices,
where Corner storage previously permitted contiguous copying. That changed path is an actual
cost of compact source storage, not another central-validation pass.

The final application buffer still has C tuples and retains its complete owned-output checks.
No comparison-specific expansion cache or duplicate final field is introduced to hide the
extraction cost. Other nominal deltas, including Pipeline and OBJ1024 preparation, do not meet
the declared both-IQR rule in both rounds. Two repeated gains and two repeated regressions
describe the 24 paths; this change does not establish an overall loading-speed improvement.

## Final qualification

Core/Postprocess all-feature nextest passes 1,058 tests with six existing skips. Strict affected
all-target/all-feature Clippy and the independent assets consumer's 145 tests pass. The initial
five old domain/work expectations were migrated and their focused retry passes. Exact Smooth
work now follows the three actual Vertex outputs; its original cancellation poll frontier,
original Scene, failure cause and physical-release assertions remain.

Independent review and real downstream execution found additional stale Corner assumptions
in the Scene consumer, lifecycle seeds and README example. These callers are migrated,
including a second actual batch-consumer failure reached after the first fix. Their original
red logs remain. The existing unused-vertex test now includes V=4/C=6, independently protecting
the coverage condition. Source origins, non-Normal fields, indexed sampling, detached reports
and owned application output retain their original assertions.

The integrated ordinary build is byte-identical to the measured candidate above. Its updated
source association includes the follow-up tests and consumers. The final source freeze covers
947 Rust inputs, manifests and maintained scripts.

| Executed check | Result |
| --- | --- |
| Rust 1.95 all-feature workspace nextest | 2,881 passed, six existing skips |
| Rust 1.95 strict workspace all-target/all-feature Clippy | Pass |
| Workspace doctests, warnings denied | 29 passed |
| Independent assets consumer | 145 passed, one existing skip |
| Independent Scene consumer, all four formats and external parser | Nine passed |
| Fuzz library and all fuzz binaries | 16 passed; every binary compiles |
| Strict assets Clippy and workspace/consumer formatting | Pass |
| Rust 1.100 strict workspace libraries and independent Scene consumer | Pass; nine consumer tests passed |
| Actual offline archives | Ten crates, 445 exact Rust members; twelve feature consumers passed |
| Archive-based independent format and direct glTF conformance | Eight passed each; one existing exporter skip |

The original independent review remains `Ready with fixes` for its immutable dispatch snapshot:
three confirmed caller/documentation findings and one test-coverage suggestion. A separate
parent closure records the fixes and actual red-to-green executions. The original receipt is
not rewritten to imply it reviewed those later fixes. All review and finish agents are closed.
The README snippet was aligned statically; its no-group quad behavior is exercised by the
independent batch consumer and lifecycle seeds rather than a separate snippet compiler.

## Final complete matrix and whole-child memory

Two final runs use the same ordinary executable against pinned Assimp on all 14 inputs and
110 paths. Each path retains twenty fresh children after three excluded children, alternating
engine order. Every original analytic/precision check passes. The
[220-row complete export](2026-11-14-compact-generated-normals-complete-lanes.csv) contains
all medians, IQRs and contemporaneous ratios. It is a current-source comparison, separate from
the matched treatment experiment above; historical medians are not used as new A/B controls.

Selected final memory-input medians, microseconds, round one / round two:

| Endpoint | Baozi | Assimp |
| --- | ---: | ---: |
| OBJ1 prepare | 40.7915 / 41.6665 | 4.8335 / 4.896 |
| OBJ1 pipeline | 234.6875 / 244.958 | 824.917 / 842.646 |
| OBJ16384 prepare | 667.3955 / 670.6665 | 536.771 / 536.3545 |
| OBJ16384 pipeline | 3316.7295 / 3358.479 | 3305.8955 / 3384.6875 |
| GLB32 pipeline | 402.5835 / 383.104 | 190.9795 / 189.021 |
| STL1 import | 77.896 / 87.646 | 15.354 / 16.4795 |

The final OBJ16384 pipeline is close to Assimp in these observations, while its preparation is
about 1.24–1.25 times Assimp. Neither fact explains OBJ1's much larger relative preparation
cost or the remaining GLB and small-STL residuals. Forty-six/forty-five paths exceed 1.2 times
Assimp in the respective runs; sixteen exceed three times in both. The overall goal remains
open. These are endpoint comparisons, not an aggregate library winner.

The existing separate Darwin whole-child RSS method retains three children per engine for
five original cases. Medians below are bytes; they include the complete process, not just the
generated Normal payload.

| Case | Baozi RSS | Assimp RSS | Baozi / Assimp |
| --- | ---: | ---: | ---: |
| OBJ16384 | 16,089,088 | 26,853,376 | 0.599 |
| Grid128 | 25,214,976 | 38,060,032 | 0.663 |
| GLB32 | 5,226,496 | 3,031,040 | 1.724 |
| F64 PLY | 4,014,080 | 4,472,832 | 0.897 |
| STL1024 | 4,292,608 | 2,818,048 | 1.523 |

This single final-source RSS observation is not a matched before/after memory experiment.
It does not assign the process-level difference to Normal compaction, particularly while the
initial C scratch remains. Machine-local `compact-generated-normals-*` manifests, source
hashes, ordinary reports, qualification logs and archive receipts retain the exact evidence.
