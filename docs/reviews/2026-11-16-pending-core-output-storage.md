# Own final Core storage at its actual pending output

Fresh Scene construction and each edited candidate now keep one incrementally admitted output
reservation. Private canonical fields are ordinary inline values or fallible immutable
`SharedOutputStorage<T>` fields. Their physical sharing remains independent after publication.
Remove the former per-field ledger attribution and final-owner protocol: no supported format or
application can extract a newly built field before its candidate completes. This is a uniform
ownership correction, not a format cache or a claim that the principal latency gap is repaired.

The [execution plan](../plans/2026-11-16-pending-core-output-storage-plan.md) records the producer-to-
last-consumer boundary. Assimp 6.0.6's pending `unique_ptr<aiScene>` and ordinary field destruction
supply the ownership precedent. Baozi retains its actual incremental capacity/work/control and
failed-edit obligations; copying Assimp does not supply those additional guarantees.

## Actual storage and cleanup

`StoreOutputStorage` borrows the original executor and keeps its original reservation. Before
preparation/allocation, each factory adds its capacity/header envelope. A successful parent
replaces only its own envelope with qualified actual backing/header bytes, preserving every
nested contribution: `(B+E+C)-E+A = B+C+A`. There is no second total, arena, allocation registry,
child rollback journal, extra executor or whole-Scene up-front forecast. Real original dimension
and aggregate ceilings, coexistence and peaks remain.

Any final-field failure aborts the complete root. Its callback contains all partial values and
captures, including geometry's directory and primitives. Their cleanup precedes the one refund,
on ordinary error, runtime failure, caught action unwind and shared-header allocation failure.
Each candidate has its own reservation; dropping one cannot refund another. `StoreBuiltOutput<T>`
stores the value before its one attribution in Rust field destruction order. It stays intact
through parser return, real Validate/DraftBuilt, central destination relations, evidence, final
control and origin/generation checks. Only accepted consuming completion unwraps it. Validate and
central relations remain outside the storage callback/catch. Failed edits leave the original Scene,
its generation and payloads unchanged.

Ordinary Arc aliases preserve each actual field until its last physical owner. Sharing existing
source backing in an edit introduces no new allocation charge. Actual Arc headers still allocate
fallibly and use the existing locked triomphe 0.1.17 layout. Independent IO/dependency/evidence and
node/relation scratch owners retain their real reservation-bound lifetimes. The former retained
factory body is factored to preserve original forecast admission, attempted/completed action
prefixes, exact work/string exhaustion, weighted control and typed failures. Global Requested/
first-trusted cause precedence does not change.

Delete `try_retain_storage*`, `try_retain_inline_storage*`, `try_share_storage`,
`SharedRetainedStorage`, FinalOwner extraction/drop state, the 4 KiB extraction restriction and late
classification API/error. Delete the now producer-less `InvalidStoragePlan` vocabulary. Independent
`RetainedStorage` leases use ordinary value-before-attribution destruction. Six tests solely for
the removed per-field alias/extraction protocol retire; real action, budget, first-cause, physical
lifetime and failure tests migrate. No compatibility backend remains.

Seven root tests cover nested envelope/actual shrink, exact/one-short dimension and aggregate
admission before side effects, independent candidates, semantic/runtime/unwind/exact-work failure
prefixes, shared-header allocation failure, late cancel/generation rejection and aliases surviving
publication without charging source backing again. Four independent lease tests retain normal/
unwind cleanup, cross-thread drop barriers and panic cleanup. The bounded adversarial source
review finds no actionable defect on the supported paths; that static review is separate from
execution qualification.

## Verification and executable identity

Rust 1.95.0, main-thread sequential commands in the normal root target:

- Operation 230 and workspace 2,887 tests pass; six existing workspace skips.
- All 29 doctests and strict workspace all-target/all-feature Clippy pass.
- Independent Assets 145/one skip, Scene 10 including the external format, fuzz-library 16 and all
  fuzz binary checks pass. Workspace fmt and diff checks pass.
- Preserve initial compile failures for a test-only bytes reader, removed reader wrappers, three
  inline edit test callers and the external thread-safety old-wrapper import. They are corrected;
  none of these attempts executed a failing behavioral test.
- The final producer-less error-variant deletion is followed by workspace all-target/all-feature
  check and fmt. This vocabulary-only cleanup adds no runtime body; the preceding complete test/
  strict results remain associated explicitly with the source before that deletion.

Freeze 938 qualification Rust/Cargo files and four removed files. The ordinary build has 605 inputs.
Candidate SHA-256 is `1cec66860c5a9827f20e33b67258d89020de55c07a1ff20050566bda3c659d84`,
5,504,336 bytes. Reference `c2bb10b5` is SHA-256
`ae762d9ae7daa6460b78f35f78617aa307a690647af4bbe663c8d5633d61094e`, 5,590,880 bytes.
The smaller executable is not a latency estimate. Compiler, thinLTO/CGU1/System/unwind profile,
inputs, precision, fields, normal policy, clocks, work allowance and validators are unchanged.
All agents/builds/tests/recorders end before ordinary sampling.

## Ordinary paired measurement

Run the original eight cases/four memory endpoints, twenty retained fresh children after three
excluded warmups, reference/candidate then candidate/reference. Every original model/precision
oracle passes. The [64-row export](2026-11-16-pending-core-output-paired.csv) retains both source
medians/IQRs and each campaign's contemporary Assimp medians/IQRs. The existing descriptive screen
requires a same-direction change of at least 1 us, larger than both IQRs, in both rounds. It finds
**zero qualifying gains and zero qualifying regressions**. This is not a confidence interval.

Microseconds, round 1 / round 2:

| Memory endpoint | Reference Baozi | Current Baozi | Contemporary Assimp |
| --- | ---: | ---: | ---: |
| OBJ1 Prepare | 33.6665 / 34.9160 | 30.2080 / 32.5000 | 4.8545 / 5.2915 |
| STL1 Import | 89.5210 / 78.9375 | 87.6250 / 85.2080 | 19.0000 / 18.6870 |
| GLB32 Import | 322.1665 / 299.5210 | 300.2500 / 300.1670 | 162.3540 / 162.4790 |
| GLB32 Extract | 5.3335 / 5.3955 | 5.9585 / 6.0835 | 7.7705 / 7.8335 |
| Grid128 Pipeline | 9,774.9585 / 10,077.1665 | 9,984.5830 / 9,913.7495 | 8,133.6665 / 8,252.6875 |
| OBJ16384 Extract | 42.9165 / 44.3125 | 39.9165 / 41.8125 | 167.9795 / 166.3955 |

Small-input changes do not exceed both endpoint IQRs in both rounds. They cannot be sold as a
principal repair. Keep the concrete ownership simplification for its actual responsibility cut.

Six unchanged Prepare paths do show repeated increases beyond both IQRs, despite missing the
1us-per-round screen. Report these rather than call every change neutral:

| No-change memory Prepare | Reference us, R1/R2 | Current us, R1/R2 | Increase us, R1/R2 |
| --- | ---: | ---: | ---: |
| obj-grid-128 | 0.7290 / 0.7500 | 1.6460 / 1.8330 | 0.9170 / 1.0830 |
| gltf-shared-1 | 0.5000 / 0.6250 | 1.2915 / 1.3125 | 0.7915 / 0.6875 |
| gltf-shared-32 | 0.5205 / 0.4375 | 1.3750 / 1.2705 | 0.8545 / 0.8330 |
| stl-repeated-1 | 0.4585 / 0.5420 | 1.3545 / 1.2705 | 0.8960 / 0.7285 |
| stl-repeated-1024 | 0.4585 / 0.5205 | 1.3960 / 1.1045 | 0.9375 / 0.5840 |
| ply-f64-neighbors | 0.3960 / 0.4370 | 1.4585 / 1.2500 | 1.0625 / 0.8130 |

## Current native evidence and remaining cause

Capture the same ordinary reference/candidate STL1 memory Prepare and Import endpoints, plus
Assimp STL1 Import. Copy identical owned executables/synthetic input to `/private/tmp` solely to
avoid the already diagnosed Documents TCC launch block. Do not reuse copied-file traced latency
as ordinary performance. All five standard Processor Trace recordings and exports complete;
target exit 0, original model/precision oracle, exact main-image UUID and zero endpoint gap
checks pass. Resolve XML references and identify endpoint stack frames with the binary's actual
function-start range; symbol strings alone miss reference Prepare's split unnamed intervals.
Sum exported **self** instruction columns once per matching interval, including descendants.

| Single traced endpoint | Reference instructions | Current instructions | Assimp instructions |
| --- | ---: | ---: | ---: |
| STL1 memory Import | 107,354 | 102,805 | 85,328 |
| STL1 memory Prepare, unchanged | 207 | 291 | Not captured |

Import's current/reference instruction count is 0.958; current/Assimp is 1.205. Main `__text` Page
Cache Hits are 44/43/3 for reference/current/Assimp. This single native pair shows fewer instructions
without removing the distributed first-use footprint. It does not assign ordinary 4.56–4.61x
STL latency to exact removable microseconds or explain it as four times as many instructions.
Profile, construction and storage work are not thereby unnecessary. No tracing duration is
subtracted from ordinary measurements.

Reference unchanged Prepare has no recorded VM fault; current has one Page Cache Hit in its
actual code section. The function's emitted range grows 7,512→7,872 bytes and exported instructions
207→291, while its stack allocation shrinks 0x530→0x520. The underlying public operation is unchanged
and emits no construction/edit actions on this request. Earlier import/observation can touch a
different set of pages after this representation change. The additional observed code fault is
consistent with the ordinary no-change regression; one trace does not establish its complete
causal price. Do not add padding, eager prefaulting, a new no-control path or layout-only treatment
to disguise it. The regression remains explicitly open.

## Product coverage and remaining qualification

Two bounded static completion audits map current R1–R6/R8 and R7/R9/R11/AE1–AE4 to literal
production/consumer assertions. They find no inspected supported-path product blocker. They are
not new executions or exhaustive whole-repository verification. Correct the actual document
residuals they identify: Scene appearance storage and ADR 0009 no longer describe per-field
attribution; Postprocess README names actual work contract v34. Existing README/ADR 0044/0045/0047
also migrate. Historical review evidence retains its original source identity.

No full 110/RSS/archive campaign is inherited here. The last complete qualification still belongs
to `c95d8e7d`; its repeated small-input timing failures remain unresolved. Current-source complete
qualification and the parent goal remain active. This unit removes a concrete ownership problem
without claiming a general Rust/C++ deficit, an asynchronous fix or meeting the 1.2x aspiration.

Machine-local prefix `pending-core-output-20261116` under `target/review/format-depth-execution/`
retains the original/final verification receipts, both source freezes, candidate build inputs/
manifest, four ordinary reports, paired summary/export, native receipt/summary and actual function
starts/disassembly. The design/interface/correctness and two bounded completion audits are under
`.git/baozi-review/format-depth-execution/`. Raw native bundles stay at the owned temporary path
recorded in the receipt. No package, timing or native result from older source is relabelled.
