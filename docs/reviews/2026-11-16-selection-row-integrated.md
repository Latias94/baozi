# One captured geometry-selection table: integration and complete qualification

The integrated implementation removes one real descriptor allocation and its
separate lifecycle. It uses one Core-owned table containing each immutable
replacement view and its computed mapping, through preflight, construction, profile
remapping and detached evidence. No latency improvement or equivalence is claimed.
Two complete original 110-path rounds pass every model/precision oracle but retain
three repeated over-3x identities; a fourth path exceeds 3x in the first round only.
All five whole-child RSS cases meet the original threshold. The parent goal remains
active.

## Why the implementation is retained

The [initial trial](2026-11-16-selection-row-storage.md) was fully implemented and
behavior-checked, then withdrawn at its single-build screening gate. That history
is retained. A later [same-code signature control](2026-11-16-allocator-code-identity.md)
shows a 2.562 us executable-identity effect on GLB32 Extract. A subsequent
[prespecified four-identity cohort per source](2026-11-16-selection-row-identity-cohort.md)
does not repeat the original 1.6 us unrelated-path harm: Extract cohort deltas are
+0.05225/+0.16675 us, within both source cohorts' IQRs. OBJ1 Prepare cohort deltas
are -0.44800/-0.08325 us, also below the stated screen. These diagnostics explain
why the original single-image result is insufficient to reject the product
simplification; they neither prove equal performance nor replace normal acceptance.

The [integration plan](../plans/2026-11-16-selection-row-integration-plan.md)
reapplies exactly the reviewed 34-path patch. All 936 final qualification and 603
runtime inputs match the already executed candidate; no reconstruction from memory
or alternative implementation is used. The ordinary executable is the original
**unmodified linker-signed** `c1d30395b2c97ddb0fd0add9eb40a9397f71515f60b1975dc5fa3402ec970768`,
5,505,072 bytes. It is not a signed diagnostic cohort member. Rust remains 1.95.0,
O3/ThinLTO/CGU1/System/unwind; Assimp remains 6.0.6 at
`a79ff6bbce54d3e01186a918dc6374ed55317426`, with independent F32/F64 probes.

Core's lifetime-bound selection owner captures a descriptor iterator once into
admitted backing. Every later pass reads that same stored request; no lazy provider
or callback-purity precondition can change a morph request after dependency checks.
Actual prepared numerical/origin owners survive construction and evidence copying.
The selection owner uses Vec-then-reservation field destruction; prepared payloads
drop afterward, before consuming completion. Source/destination domains, semantic
and runtime errors, first-cause handling, real budgets/cancellation, generation and
failed-edit source preservation remain. The v35 action vocabulary removes the
separate descriptor allocation/append region and mapping-only initialization; it
adds no phantom historical work or polls. No old slice/combined-table dual backend
or custom optional-field cleanup protocol remains.

## Two complete original timing rounds

Retain all fourteen cases/110 paths, twenty fresh retained children per engine/path
after three excluded warmups, the original alternating engine order, clocks, fields,
normal policy, billion-unit work allowance, IO and precision rules. All agents,
builds/tests, native recorders and package jobs ended before collection. Source
hashes remain unchanged before/after both rounds and memory collection. The
[220-row export](2026-11-16-selection-row-integrated-complete.csv) retains absolute
medians/IQRs and ratios for every path.

| Endpoint | Baozi us R1 / R2 | Assimp us R1 / R2 | Baozi / Assimp R1 / R2 |
| --- | ---: | ---: | ---: | ---: |
| obj-repeated-1 prepare file | 33.1665 / 31.7500 | 5.3125 / 5.5625 | 6.243 / 5.708 |
| obj-repeated-1 prepare memory | 34.9375 / 32.0835 | 5.8745 / 5.1670 | 5.947 / 6.209 |
| stl-repeated-1 import memory | 69.1250 / 79.1460 | 16.8125 / 17.0835 | 4.112 / 4.633 |
| stl-repeated-1 extract memory | 1.4375 / 1.3125 | 0.4380 / 0.5000 | 3.282 / 2.625 |
| stl-repeated-1 pipeline memory | 106.6455 / 99.1045 | 35.5625 / 38.0415 | 2.999 / 2.605 |
| gltf-shared-32 import memory | 320.0000 / 318.5000 | 168.0625 / 162.6255 | 1.904 / 1.958 |
| gltf-shared-32 extract memory | 6.6250 / 6.2705 | 7.9790 / 7.6250 | 0.830 / 0.822 |
| obj-grid-128 pipeline memory | 10,288.2085 / 10,262.0210 | 8,610.3330 / 8,623.6455 | 1.195 / 1.190 |
| obj-repeated-16384 import memory | 2,385.7915 / 2,312.0835 | 2,461.6040 / 2,399.6880 | 0.969 / 0.963 |
| obj-repeated-16384 extract memory | 42.3960 / 41.6250 | 182.7085 / 178.2705 | 0.232 / 0.233 |

The rounds have 41/34 identities above 1.2x, with 32 repeating; they have 4/3 above
3x, with the same three repeating: OBJ1 Prepare file/memory and STL1 Import memory.
STL1 Extract memory is 3.282x only in the first round; its raw median and IQR stay.
Do not discard that observation because the second round falls below the threshold.
No current full-lane timing pass is claimed. Source-to-source speedup cannot be
inferred by subtracting complete qualifications collected at different times.
The independent source-paired/cohort diagnostics retain their own actual limits.

## Same-method whole-child memory

After normal timing, run the unchanged five-case Darwin pipeline/memory method with
three fresh children per engine/case. Both engines use `/usr/bin/time -l`, and every
original oracle passes. The [RSS export](2026-11-16-selection-row-integrated-rss.csv)
keeps byte medians/IQRs. These cover the whole child and are not ledger capacities,
heap-only peaks or stage-local memory.

| Case | Baozi MiB | Assimp MiB | Ratio |
| --- | ---: | ---: | ---: |
| obj-repeated-16384 | 15.0625 | 25.6562 | 0.587 |
| obj-grid-128 | 24.3750 | 36.2969 | 0.672 |
| gltf-shared-32 | 4.7344 | 2.9062 | 1.629 |
| ply-f64-neighbors | 3.6250 | 4.2344 | 0.856 |
| stl-repeated-1024 | 3.7188 | 2.6875 | 1.384 |

All five are below 3x. GLB32 and STL1024 remain above 1.2x. These are current
qualification values, not a paired memory improvement attributable to merging
selection tables.

## Behavior, real packages and source scope

The complete combined-row implementation first passes the Core/Import/Postprocess
all-feature library check after two preserved borrow-check failures are corrected
with a real lexical lifetime. Initial Core/Postprocess nextest has 1,084 passes
and one newly added test failure: it attempts to query execution after returning
an error, when the original operation correctly reports `ExecutionStopped`. The
test is corrected to inspect actual prefix and re-admit full scratch before
returning the original invariant; the focused test passes. No production stop rule
changes and no existing product test fails.

Full workspace nextest passes 2,889/six skips, 29 doctests and strict workspace
all-target/all-feature Clippy at the pre-RAII snapshot. After the one-file ordinary
Vec/token cleanup, final Core/Postprocess nextest passes 1,085/six skips and strict
Clippy passes. Independent Assets passes 145/one skip; Scene passes ten including
the third-party format; fuzz library passes sixteen, all fuzz bins check, and fmt
passes. Removing a final unnecessary comment rebuilds the identical normal binary.
The bounded independent correctness review applies before the one-file cleanup;
Main's separate field-drop follow-up and final actual checks cover that change.
These scopes are preserved rather than relabelling an earlier workspace execution.
All 936 final inputs match exactly after reintegration, packaging and collection.

The new current-source offline rehearsal passes. Ten actual archives contain
exactly 440 Rust members with identical expected names/bytes. Twelve registry
feature configurations build and execute, the independent parser/application
passes eight tests against extracted package artifacts, and direct glTF conformance
passes eight with its existing export-only ignore. No historical archive bytes or
execution are substituted. No upload, PR, push or package publication occurs.

The format/extension acceptance mappings from the prior full product audit remain
applicable to unchanged format producers. Their literal STL/OBJ/MTL/PLY/glTF
precision/domain/source assertions, selected handoff and failed-source preservation
are exercised by the actual current tests/consumers. R7/AE4 remains the independent
public Format/options/dependency/authoring route against real package artifacts.
This integration changes the common selected-edit transport, not production format
breadth. R8/R9 retain stable dependency requests, typed details, source preservation,
owned evidence and final-generation IDs. R11 deletes the redundant transport and
updates maintained docs/v35 consumers without a compatibility route. R10/U9 still
have the explicitly measured timing failures above; all original requirements and
1.2x aspiration remain visible.

Local `selection-row-integrated-20261116-*` owns the exact normal executable/source
association, both full timing reports and RSS. `selection-row-integrated-final-20261116-*`
owns the exact source freeze, new package log/receipt and archive member-byte check.
The original candidate behavior freezes, full/targeted receipts, bounded review,
red outcomes, withdrawn trial and identity diagnostics keep their original names.


## Current-source native Prepare observation

A subsequent bounded recording observes the actual committed `4293c8ac` normal
`c1d30395` executable on original OBJ1 memory changed Prepare. Recorder and target
exit zero, the original model/precision oracle passes, actual executable UUID and
function-start endpoint membership match, and exported endpoint gaps are empty.
Source remains exactly the 936 committed qualification inputs; no code, clock,
normal policy or work allowance changes. This is one instrumented execution,
not a new ordinary qualification or a source-paired latency experiment.

It executes 36,154 user instructions, including 18,537 main-image instructions.
It observes twenty code-page and one constant-page Page Cache Hits. The prior
`cf5c0ab3` native observation had 38,736 instructions and twenty-one code pages.
Those captures have different source/binary/process states; their difference is
not an ordinary time saving or proof of a single changed mechanism. The current
full ordinary Prepare medians above remain the timing authority.

Actual inclusive subtrees include source input preparation 7,608 instructions,
normal generation 3,687, candidate materialization 11,030 and primitive retention
4,692. They overlap and must not be added or described as removable costs.
Original action begin/complete entries are observed 27/32 times; the original
poll entry appears 21 times. These are actual observed function entries, not
reconstructed counts of all inlined actions or retained descriptor rows. Some
nearest-symbol names at stubs are misleading and are not assigned product duties.
The remaining cost still spans necessary preparation, storage and final completion,
with a broad first-use footprint. No new deletion or thread/async explanation is
selected solely from this tree.

Local `current-selection-row-prepare-20261116-*` retains the actual recording,
original worker JSON/oracle, UUID/function starts, endpoint/user/main counts,
page operations and unchanged-source verification. Its native evidence applies
to current `4293c8ac`; older `cf5c0ab3` traces keep their historical identity.

## Owned numerical input: changed premises, no selected rewrite

A bounded source audit revisits the previously recorded scratch-to-final numerical
copy after pending-root accounting. Two old premises no longer apply: shared final
fields have no per-field attribution, and the finite scalar pool stores `Vec<T>`,
not `Vec<Finite<T>>`. Safe consuming flattening of generated tuple vectors is
available. Generated Normal values and completed OBJ segment Positions nevertheless
still enter through borrowed views and copy into a new canonical Vec. Binary STL
does not supply an already decoded complete numeric Vec to adopt.

An existing-method gap is not a reason that the copy must remain. A complete
replacement must consume the actual owner, transfer its already live backing
from Scratch to Output without double admission or an uncovered interval, admit
the real new shared header, qualify destination predicates and preserve the
prepared/selection/evidence/failed-Scene lifetimes. Current resizing and output
classification do not perform that cross-dimension transfer. Normal generation's
predicate also differs from attachment, so successful generation cannot silently
replace destination qualification.

The audit establishes those changed premises and remaining concrete obligations;
it does not establish a complete small handoff implementation or an impossibility.
The native inclusive instruction counts do not separately price numerical copying.
No new registry, provider framework, unsafe conversion, validation bypass or
performance candidate is selected by this source-only result. The bounded report
is `.git/baozi-review/format-depth-execution/owned-numeric-after-pending-root-20261116.md`.

## Current normal generation and final-field retention

The subsequent diagnostic prices the two complete function intervals on actual
`4293c8ac`: Postprocess `normals/input.rs::generate` and Core
`selected/writer.rs::retain_generated`. It uses the existing isolated build source,
two nonoverlapping intervals and one stderr observation after each stopped
interval. No mathematical loop, action, budget, allocation or validation is
removed. Each of four original memory cases has 23 fresh children per round;
exclude the first three, reverse case order in round two. All 184 diagnostic
children pass the original semantic/precision oracle. Eight plain `c1d30395`
controls also pass, and their complete non-time JSON matches all corresponding
diagnostic children.

| Case | Final Normal tuples | Generation us R1 / R2 | Final-field retention us R1 / R2 | Retention / instrumented Prepare R1 / R2 |
| --- | ---: | ---: | ---: | ---: |
| obj-repeated-1 | 3 | 3.4165 / 4.4995 | 1.2500 / 1.3750 | 3.891% / 3.569% |
| obj-repeated-1024 | 3 | 35.5835 / 39.2290 | 1.2080 / 1.4585 | 1.868% / 1.963% |
| obj-repeated-16384 | 3 | 517.0625 / 499.4170 | 1.5205 / 1.5415 | 0.270% / 0.284% |
| obj-grid-128 | 16,641 | 1,150.2295 / 1,145.7705 | 39.8125 / 39.9170 | 3.218% / 3.231% |

These are interval medians; the percentage is the median of each child's ratio.
The [eight-row export](2026-11-16-current-normal-retention.csv) preserves medians
and IQRs. Generation includes real scratch, workspace, kernel and cleanup. Final
retention includes real admission, allocation, destination checks, copying and
the shared header. Neither interval is pure arithmetic or pure memcpy, and
neither is entirely removable. Outer Prepare includes logging and instrumentation
effects; its remainder is not a measurement of removable framework work. None of
these values replaces the normal timing qualification above.

Current compact Vertex normals leave only three final tuples even on repeated
OBJ16384. The older roughly 100 us retention observation therefore cannot price
this implementation. The current complete small-OBJ final-field interval is only
1.25–1.38 us; it does not explain the roughly 27–29 us ordinary Baozi/Assimp
Prepare gap. This result does not justify a large Scratch-to-Output transfer
protocol as the principal repair. The much larger repeated-OBJ generation loop
is a separate responsibility, not evidence of a large final copy.

Diagnostic SHA-256 is
`5a717def0202ff8b29866de42f4eb8bc697f8203e8f51fc384c55d853c4d55c7`.
All 1,666 isolated baseline inputs are restored; all 936 production qualification
inputs and the ordinary `c1d30395` executable are unchanged. Build and collection
exit zero, and no recorder, collector, build or test remains active. Local
`current-normal-retention-20261116-*` retains protocol, source/build manifests,
184 observations, eight plain controls, receipt and verified summary. This is
diagnostic evidence only; production and full qualification still belong to
`4293c8ac` and the parent goal remains active.
