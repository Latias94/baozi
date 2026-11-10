# Concrete output execution: real code sharing, rejected latency result

KTD17 achieved actual production code sharing and passed full correctness qualification. It was
then rejected: two contemporaneous ordinary rounds established seven repeated regressions and no
gain beyond both endpoint IQRs. All 53 owned Rust changes were removed after hash checks in main
and the isolated build source. Accepted production remains `abb3878` with the v8 work contract.
The active performance goal and U9 remain incomplete.

## What the candidate changed

Core construction, Selected and Space reconstruction, scratch admission and central validation
used one concrete `StoreOutputExecution`. The existing action state, storage loan, polling loan
and reserved-row build control no longer carried the import/postprocess owner/progress triple.
General public ledgers, typed progress rows and genuine factory payload/preparation/rejection
types stayed intact. No new backing representation, ledger, account, execution scheduler or
validation inheritance was introduced.

The hidden output/build/reservation signatures deliberately lost obsolete generic parameters.
Output openings bound an optional actual typed progress pair; the concrete executor synchronously
reported completed/total values through the original authority. Import still emitted Validate at
the real built-tables boundary and retained DraftBuilt on later rejection. The forwarding
`ScopedAuthoringControl` was deleted. General `LiveReservation` retained its owner brand, while
store reservations safely moved the original Arc/Weak edges and disarmed the moved token.

The candidate preserved the accepted full validation and v8 work schedule. Typed morph and
precision errors, first-cause precedence, shared 256-credit control debt, caught-panic rejection,
source/domain/origin identity, physical-before-attribution release and final account eligibility
were intended to remain unchanged. `record_terminal_cause_with_precedence` was compared directly
with accepted source and is byte-equivalent. No new forced outlining, no-inline/cold barrier,
black box, compiler profile, linker flag or benchmark path was added.

## Static qualification

Both workflows actually reached the same central function at `0x10009bf54`: the import caller
entered Core's concrete `SceneConstruction::materialize`, while changed edits called from
`SceneEditTransaction::build`. That common function called the single geometry, deformation,
animation and profile algorithms. The result was checked through actual disassembled call
instructions, not inferred from generic source names or absent symbols.

| Identified code scope | Accepted bytes | Candidate bytes |
| --- | ---: | ---: |
| Six central/domain algorithm groups | 73,716 at twelve addresses | 40,248 at six addresses |
| Named Core/Operation spans | 1,910,496 | 1,810,968 |
| Named Core/Operation/Import/Postprocess spans | 3,440,212 | 3,340,560 |
| Complete executable `__text` | 5,609,184 | 5,529,976 |

Address-deduplicated named spans include the corresponding helpers, adapters, closures and
destructors. They do not label all code removable or prove a complete attribution of total text.
The full text cross-check also decreases, by 79,208 bytes. Necessary fresh/Space factory builders
remain genuinely different; the experiment did not demand one universal factory body.

The exact ordinary build uses Rust 1.95 release, System allocation, ThinLTO and one codegen unit.
Cargo's JSON output identifies its real artifact. All 1,653 frozen inputs agree before and after
building, including 505 actual compiled workspace inputs. This passed KTD17's static gate; it
did not qualify latency.

## Behavior qualification

The integrated candidate passed 3,678 workspace tests with six existing configured skips and all
78 doctests, including compile-fail capability examples. Separate consumers passed 142 assets
tests with one existing skip, nine scene tests and 16 fuzz lifecycle/seed tests. Workspace,
assets, scene and fuzz-library strict Clippy passed, together with all relevant format checks.

Three focused new cases exercised the actual bound progress pair across dynamic and finite
openings, original row/coalescing continuity, same-ledger callback release, absent reporting
without extra polls, and exact foreign-ledger reservation rejection after safe owner transfer.
Existing tests retained returned-owner destructor panic, extension disposal, debt, final double
poll, semantic detail, Validate cancellation and physical lifetime assertions. Independent
review of the frozen 53-file delta found zero remaining P1/P2. No failure-priority rule or old
poll ordinal was weakened to make these checks pass.

## Two ordinary rounds

Each round compared immutable accepted/candidate binaries over the existing nine-case, 36-lane
memory subset, using three discarded fresh warmups and 20 retained fresh alternating engine
pairs per lane. Assimp remained the maintained 6.0.6 F32/F64 control. All lanes succeeded
semantically for both binaries in both rounds. No Cargo, test, profiler or other measurement ran
concurrently. Candidate and baseline preparation/extraction boundaries remained unchanged.

Representative Baozi medians below are microseconds; the complete decision preserves both
endpoint IQRs and every passing or failing lane.

| Workload / stage | Round 1 accepted → candidate | Round 2 accepted → candidate |
| --- | ---: | ---: |
| STL1 / unchanged prepare | 2.896 → 4.917 | 2.605 → 4.354 |
| GLB1 / unchanged prepare | 2.792 → 5.271 | 2.625 → 4.813 |
| GLB32 / unchanged prepare | 3.480 → 6.167 | 3.500 → 5.417 |
| GLB32 / extract | 10.209 → 12.146 | 10.584 → 11.896 |
| One-face OBJ / changed prepare | 147.125 → 134.771 | 146.083 → 129.708 |

Repeated differences exceeding both endpoint IQRs occur in six unchanged preparation lanes
(STL1, GLB1, GLB32, PLY1, grid2 and grid128) plus GLB32 extraction, all regressions. The one-face
changed-preparation medians decrease in both rounds, but their differences do not exceed both
IQRs: accepted/candidate IQRs are 32.146/37.625 us and 28.157/20.270 us. No lane meets the
prospective repeated-gain criterion. Seventeen candidate lanes remain above 3x in each round.

This rejects the implemented execution cut, despite successful sharing. It does not imply that
shared code is inherently slower, that changed preparation has no directional difference, or
that full central validation dominates the unchanged path. The unchanged path does not run
the central algorithms. Its regression motivates examining the actual control/caller path and
any lost specialization separately; no causal conclusion follows from the text reduction alone.

## Independent delivery-extraction contrast

A subsequent bounded static review showed that unchanged preparation does not call the new
common poll body. Its successful read-only completion instead gained an absent-observer delivery
helper call and a surviving cancellation-closure call. Initial default-checkpoint elimination
still worked; the preparation caller frame shrank by 48 bytes with the same probe count. The
evidence did not support blaming the full regression on common polling or caller-stack growth.

One isolated contrast then changed only accepted v8's delivery function: its existing body moved
behind the same unannotated generic helper used by KTD17. Generic polling, storage, Core,
Postprocess and the consumer remained accepted source. Static inspection reproduced both added
final-control call edges. All 142 existing selected control/progress/cancellation tests passed.

Two contemporaneous ordinary comparisons covered six unchanged cases and their prepare/extract
lanes, using the existing clocks, three fresh warmups and 20 retained alternating pairs. All 12
lanes passed semantics in both rounds. Every prepare increase exceeded both endpoint IQRs in
both rounds. Five cases also met the prospective reproduction threshold of at least 1 us per
round; GLB32's first-round increase was smaller. Representative medians are microseconds:

| Workload / prepare | Round 1 accepted → extraction-only | Round 2 accepted → extraction-only |
| --- | ---: | ---: |
| STL1 | 2.667 → 3.979 | 2.646 → 4.167 |
| GLB1 | 2.583 → 3.958 | 2.562 → 4.188 |
| PLY1 | 2.708 → 4.125 | 2.438 → 4.167 |
| OBJ grid128 | 3.188 → 4.708 | 3.209 → 4.667 |

This establishes a harmful delivery-extraction treatment on the accepted implementation,
including its natural code-generation/layout effects. It does not assign every nanosecond to
the call itself or explain KTD17's entire regression. GLB32 extraction moved directionally
upward but did not exceed both IQRs in either round. Its separate KTD17 regression remains open.

`readonly-delivery-extraction-*` artifacts preserve the one-file source treatment, executable
`16d5c4b3ea901a7d4d8a2fcc91502f843cf0cf5c057a5b4ea728772cec1cb441`, build/static decisions,
existing tests and raw ordinary reports. Only the isolated `control.rs` was changed; its treatment
hash was checked before restoring accepted contents. Main was never modified. This supplies new
evidence for one explicitly bounded visibility repair experiment, not acceptance of KTD17.

## Single visibility repair variant

KTD18 reconstructed the exact 53-file KTD17 implementation and added only `#[inline(always)]`
to `deliver_progress_to`. No Rust semantic body changed from the behavior-qualified candidate.
Integrated all-target/all-feature compilation passed. The static gate confirmed local observer
and cancellation absence handling on successful read-only completion, no extracted-delivery call
in preparation, eight whole-body cancellation-helper call sites rather than KTD17's nine, and
continued actual import/edit convergence on one central address. All six shared algorithm groups
still totaled 40,248 bytes; complete text was 5,531,348 bytes, below accepted 5,609,184.

All 457 selected existing control/progress/cancellation, factory and typed-storage tests passed.
Two contemporaneous ordinary36 rounds then passed all semantic lanes but failed retention again.
The broad approximately 2 us unchanged-prepare regressions mostly disappeared. No improvement
exceeded both endpoint IQRs twice, while grid128 import, preparation and pipeline still had
repeated regressions. Eighteen candidate lanes exceeded 3x in each round.

| Workload / stage | Round 1 accepted → repair | Round 2 accepted → repair |
| --- | ---: | ---: |
| STL1 / unchanged prepare, us | 2.708 → 3.250 | 2.583 → 2.917 |
| GLB32 / unchanged prepare, us | 3.604 → 3.896 | 3.479 → 3.812 |
| One-face OBJ / changed prepare, us | 147.438 → 128.563 | 147.042 → 124.209 |
| grid128 / import, ms | 20.938 → 21.458 | 20.873 → 21.662 |
| grid128 / pipeline, ms | 21.958 → 22.405 | 21.976 → 22.437 |

Changed one-face medians again moved downward without passing the dispersion criterion. The
grid import/pipeline increases exceeded both IQRs in both rounds, despite still meeting their
absolute 3x ratios. The repaired variant is therefore rejected; the causal diagnostic remains
useful, but does not justify retaining the larger execution cut or tuning it further.

`visible-delivery-execution-*` artifacts preserve the variant, actual binary, static checks,
focused tests, both ordinary rounds and the decision/rollback. Binary SHA-256 is
`a597ab65e767a671780593c488605e58f8688510edf8a022b37ab2c188945e38`;
the source-input fingerprint is
`da8a43a7b3d1f99148ac9914d820a0ada175a943a1737c3f37dd82f0e4e1fb3e`.
All 53 owned Rust files matched frozen hashes before restoration in main and the isolated build
copy. Main returned clean. No repaired execution backend, additional inline sweep or other
production tuning remains. Continue attribution on accepted source rather than extending this
failed variant.

## Evidence and owned cleanup

Machine-local `target/review/format-depth-execution/concrete-execution-*` artifacts preserve the
full source, binary, build manifest, patch, static decision, two ordinary reference/candidate
reports and all raw child records. The candidate binary SHA-256 is
`85e5fc6f6d7ee2eb78cfba44800eb59a220311f2f2db8db7ea4d052151f16c6c`;
the source-input fingerprint is
`dd3e6acd727bd8429d33e79c7e071aea0232de9ad36cc419f99fd5b187e39c4a`.
`concrete-execution-decision.json` owns the rejection and links its exact rollback receipt.

Private feasibility, implementation and independent review reports, baseline/candidate linked
inventories, disassembly and the 53-path freeze remain under
`.git/baozi-review/format-depth-execution/`. Before removal, each of the 32 Operation-owned and
21 main-owned files matched its frozen candidate hash in main and the isolated source. Only
those owned files were restored to their accepted contents; no unknown edit was overwritten.
No candidate execution facade or compatibility backend remains in production.

The rejected candidate did not run an unnecessary complete 110-lane, RSS or archive campaign
after its ordinary failure. The [accepted-runtime checkpoint](2026-11-11-accepted-runtime-checkpoint.md)
still owns the latest complete 110-lane, RSS and actual archive results for `abb3878`: 43 timing
lanes fail in both rounds, while selected memory and package gates pass. Those results cannot
qualify a later runtime.
