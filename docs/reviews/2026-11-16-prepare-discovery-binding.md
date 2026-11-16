# Retain discovered inputs through preparation

Prepare now consumes the first changed primitive's discovered field binding and
remaining selection instead of discarding them and rebuilding canonical input
selection. The same standalone operation performs immutable numerical preparation,
then moves into the mutable Scene transaction. Two original 32-memory-path source
comparisons have zero qualifying gains and zero qualifying regressions. This
repairs a redundant data flow; it does not repair the principal cold-call latency
gap or establish equivalent performance.

## One discovery, original operation, actual storage

The [plan](../plans/2026-11-16-prepare-discovery-binding-plan.md) replaces Boolean
discovery with an optional captured `Discovery`. It contains the first primitive's
actual spatial binding, prefix position and remaining cursor. The shared Scene
borrow covers discovery and owned preparation in one lexical scope. Its result
contains only the original operation, owned prepared values or cause, options,
generation ID and scalar resource facts. Once all borrowed views end,
`SceneEditTransaction::from_operation` attaches the mutable Scene. Delete the old
early-start constructor and migrate its real test consumers. No operation,
coordinator, ledger, policy, work/debt state or scratch ownership restarts.

Ordered target IDs keep the initial complete caller-order lookup/ordering pass
and ordinary fallible cursor lookups, without a selection Vec. Unordered targets
keep the existing sorted reference Vec and its exact backing. Host admission
covers its actual capacity until the original ledger adopts that capacity before
numeric/prepared allocations. The same Vec drops before its reservation; no
release/reallocation gap or double-charged reduced ceiling exists. The ledger
observes its real overlap with generated and prepared buffers.

The first binding is consumed once. Unchanged prefix rows require only ID backfill;
the remaining cursor advances without spatial rebinding of that prefix. Delete
`SelectedPrimitives::resolve`, its second many-selection allocation, repeated sort
and duplicate pass, and the repeated first spatial scan. Summary and all-unchanged
requests still create no canonical operation. The v36 work vocabulary counts
actual remaining lookups, discovery, backfill, numerical work and construction;
deleted steps receive no synthetic charges. Maintained consumers and docs migrate
without a v35 compatibility route.

Actual replacements retain Position/width/orientation, morph/tangent dependencies,
source identity and Core destination qualification. No-op items do not repeat
Position qualification solely because a later item changes. Public Core
construction already constrains nonempty Position schema; no public valid-Scene
missing-Position behavior change is established. Lookup failure still precedes
duplicate/semantic rejection. Preparation errors attach the original operation
after their source borrows end and reuse existing no-output completion, with no
new terminal mapper. Real control, first observed trusted cause, failure cleanup,
zero rejected publication and failed-edit source preservation remain.

## Executed verification and integration corrections

Final source has 936 frozen qualification inputs and 603 ordinary runtime inputs.
Workspace nextest passes **2,892 with six existing skips**, strict workspace
all-target/all-feature Clippy and fmt pass, Assets passes 145/one skip, Scene passes
ten including the external format, and fuzz library passes sixteen with every
fuzz binary checking successfully. Twenty-nine doctests pass before the final
private optional-result simplification; final workspace/strict/consumers cover
that simplified representation. Those source scopes remain distinct.

New and migrated real-interface tests cover first binding once across ordered,
unordered and whole-Scene requests; unchanged prefix/changed tail order; actual
same-backing adoption, overlap denial and destruction; leaf denial without its
effect; cancellation prefixes; and zero-storage ordered no-op completion. Core's
late-attachment regression retains one completed action and a live 64-byte scratch
owner across the move, observes release, and completes an actual geometry edit
with correct source target and new generation.

The first library compile catches an incorrect Owner import and a discovery
temporary whose destructor extends the shared borrow. Correcting the import and
using the explicit shared lexical scope closes both. Joint test compilation then
finds one explicit-generic Core fixture still calling the removed constructor;
it migrates to original raw startup plus attachment. The first executed joint
suite has 1,086 passes and two stage-assertion failures. Removed prework lets the
same six-action denial reach the real Triangulation stage, retaining original
Ledger value 5/limit 4 and total attempted/completed 7/6. The adoption regression's
numeric denial correctly belongs to Normal, retaining Live/ScratchBytes value
144/limit 96. Tests now check those exact stages; the latter additionally checks
the actual selection capacity plus the 48-byte normal envelope. Both targeted
tests pass before complete final verification. No production budget or precedence
rule changes to satisfy them.

Strict Clippy identifies the bespoke Unchanged/large-Changed enum. Ordinary
`Option<Discovery>` replaces it without Box allocation or a lint exemption. The
final workspace and strict runs occur after that change. A bounded independent
source review finds zero concrete production defects in six recorded files; it
precedes this private optional representation and does not replace actual tests.
All implementation/review agents close before timing.

## Ordinary comparison and limits

Reference is normal `e47543af` from `4e5bd108`. Candidate is normal SHA-256
`ae5f1b8b03aa682f8ffeb237387d99d027ec586dd933c9d325f7d0cd087cea9f`,
5,525,104 bytes. The normal file grows 20,304 bytes; source-level deletion is not
a linked-size or executed-footprint improvement. Both use the original Rust
1.95.0 O3/ThinLTO/CGU1/System/unwind profile, corpus, clocks, fields, normal policy,
billion-unit allowance and Assimp 6.0.6 F32/F64 controls. Each path/engine retains
twenty fresh children after three excluded warmups; reverse source-campaign order
in round two. All agents, builds/tests, recorders and other collectors end before
collection. Every original model/precision oracle passes in all four reports.

| Memory endpoint | Reference us R1 / R2 | Candidate us R1 / R2 | Candidate's Assimp us R1 / R2 |
| --- | ---: | ---: | ---: |
| OBJ1 Prepare | 31.1245 / 32.1460 | 34.5625 / 33.5415 | 5.0630 / 5.5000 |
| STL1 Import | 67.2290 / 69.1460 | 72.5830 / 80.1040 | 15.9580 / 17.8540 |
| GLB32 Import | 293.5205 / 299.0005 | 320.8960 / 328.4375 | 172.0420 / 171.7500 |
| Grid128 Pipeline | 10,251.8750 / 10,255.2290 | 10,431.9375 / 10,240.4790 | 8,681.4170 / 8,602.8125 |

The [64-row export](2026-11-16-prepare-discovery-binding.csv) keeps every absolute
median/IQR, control and delta. The prospective screen requires the same direction
twice, an absolute change of at least 1 us and a delta exceeding both source IQRs.
Zero paths qualify in either direction. OBJ1 Prepare is nominally slower by
3.4380/1.3955 us, within both IQRs of roughly 11–12 us. STL1/GLB32 Import medians
also rise without exceeding both source IQRs. Do not reinterpret these observations
as a speedup, equal performance, a component price or evidence that duplicate
binding explains the cold-call gap.

Retain the independently specified data-flow/selection-lifecycle simplification
with those measured limits. At this implementation checkpoint, the most recent
complete qualification still belongs to
[runtime 4293c8ac](2026-11-16-selection-row-integrated.md). Subsequent
[current-source qualification](2026-11-16-prepare-discovery-qualification.md)
covers committed `39bda189` with new actual packages, two complete 110-path rounds
and five RSS cases. It still has the same three repeated timing failures. Parent
R10/U9 and every original timing requirement remain open. The next attribution
remains the actual first-call execution rather than another copy or validation
bypass.

Local `prepare-discovery-binding-20261116-*` preserves both red/green integration
receipts, the two source freezes, actual review hashes, complete checks, normal
build/source manifests and four ordinary reports/raw children. The bounded review
is `.git/baozi-review/format-depth-execution/prepare-discovery-binding-correctness-20261116.md`.
