# Carry only selected Scene changes through geometry edits

The current geometry-edit candidate carries `SceneTableChanges`, including five
replacement-domain slots that the selected producer always leaves empty. Keep
the existing geometry and Profile changes in one smaller concrete owner from
construction through acceptance, commit and retirement. Space conversion keeps
its actual broader domain owner. Do not introduce a generic changes framework.

The accepted runtime is `dfa6373cebb792df8db52b262256ebc942b107c1`, with current
qualification in the [sharing report](../reviews/2026-11-17-explicit-geometry-sharing.md).
Its ordinary binary SHA-256 is
`f5b340dcc48fd5cc0aac6327382aeb80aae17680bc1d2753b3108a8dae86f787`.
The original OBJ1 memory Prepare still costs 34.7500 / 32.8960 microseconds versus
Assimp 6.0.6 at 5.1875 / 4.5415. This unit does not treat STL Import.

## Observed mechanism and limits

A successful current original OBJ1 Prepare Processor Trace has 36,593 executed
instructions and no endpoint gaps. The exact public hidden integration type
probe reports 1,376 bytes for `SceneGeometryEditCandidate` and its Result, versus
56 bytes for `SceneEditRejection<usize>`. The success payload dominates this Result.

Current main-image indirect symbols and actual taken native caller PCs verify
nineteen `_memcpy` sites in `run_prepared`. Their constant widths sum to 20,408
bytes when each observed site is counted once; 4,102 executed instructions lie
in those copy calls. Several actual sites copy 1,376 bytes. These are locating
observations, not general dynamic-copy totals or removable microseconds. Other
operation and result owners also travel through this function.

The broader export labels 7,713 instructions as `_platform_memmove`; only the
verified main callsites establish the ownership target here. Implausible external
symbol labels must not be interpreted as executed application modules.

Machine-local source and native evidence:

- `.git/baozi-review/format-depth-execution/selected-candidate-ownership-20261118.md`.
- `target/review/format-depth-execution/current-edit-value-sizes-20261118.json`.
- `target/review/format-depth-execution/current-obj-evidence-20261117-verified-run-prepared-copies.json`.
- The current native receipt, disjoint map, indirect symbols and disassembly under
  the same `current-obj-evidence-20261117` prefix.

The expected latency benefit is unknown. The source cut is now complete enough
to implement and inspect; another general audit is not a prerequisite. Size or
instruction reductions alone will not establish an ordinary performance gain.

## Concrete ownership decision

Use `SelectedSceneChanges { geometry: GeometryChanges, profile: ProfileChanges }`.
The existing `ProfileChanges` includes actual optional state and metadata payload
owners. Keep their real metadata removal, remapping and compaction. Preserve field
destruction order and the one admitted output root.

Keep that type throughout selected planning, construction, the geometry candidate,
the selected rollback guard, the existing owning Operation finisher and the returned
retired-owner value. Do not convert it back into a broad changes object.

Replace mixed selection/space bound plans with two explicit plans. Remove the
private edit-kind, storage-kind and facts unions and their impossible-pair checks.
Geometry and Space already have separate opaque public build/complete methods;
their private candidates should carry their actual owners directly.

Only selected sparse Batch changes need the applied-prefix rollback guard. Space
currently produces Unchanged or Bulk geometry and can retain its uncommitted broad
root through the existing finisher, committing it only after acceptance. Use two
concrete completion bodies; do not add a guard trait, output slot, borrowed completion,
new control protocol, error erasure, compatibility path or heap box.

## Implementation scope

Core production writes are limited to `store/typed_storage.rs` and
`store/construction/node_scene/edit/`:

- `plan.rs`, `graph.rs`, `transaction.rs`.
- `transaction/selected.rs`, `transaction/evidence.rs`.
- `transaction/publication.rs`, `transaction/publication/pending.rs`.

Migrate private callers in `transaction/selected/tests.rs`, `normals_tests.rs` and
the inline concrete-facts assertion in `transaction.rs`, retaining their semantic
assertions. No new layout-only tests are required. Update the actual ownership
descriptions in ADR 0045 and the PostProcess README after the implementation.

Operation, fresh Import, numeric writers, captured-row storage, public postprocess
signatures and report/remap representations stay outside this implementation unit.

## Evidence and verification

This is an ownership representation change with unchanged public behavior. The
current-source integrated tests provide the baseline characterization. Reuse the
existing selected metadata, source lifetime, sparse rollback, final cancellation,
foreign origin, generation failure/panic and exact admission assertions. Change
only private construction callers required by the retired types, without weakening
their observable assertions. Add a test only if the implementation exposes a real
coverage gap in a changed responsibility.

The parent owns all toolchains, sequentially with Rust 1.95 and the root target.
Start with Core/PostProcess all-feature checks and tests, strict affected Clippy,
public Assets/Scene consumers, affected doctests and fmt. Preserve the original
Scene on every returned error, real profile owners and metadata compaction,
first trusted failure plus supplemental cancellation, final generation/IDs,
post-Scene report lifetime, actual budgets and payload-before-attribution disposal.

Build the normal executable from frozen inputs using the established absolute
isolated source and ordinary settings. Check that both candidate and Result become
smaller, and inspect the actual new selected copy chain without layout/hint tuning.
If the complete ownership mechanism does not land, retire the trial rather than
adding another adapter. After all workers and toolchains finish, use the original
32 memory paths in both comparison orders, including changed/unchanged Prepare,
Space/pipeline and multi-primitive controls. Keep models, fields, precision,
report destruction, clocks and Assimp pin unchanged.

Report all absolute medians and spread. Do not retain a neutral trial solely for
smaller types or code. Any retained user-facing or architectural improvement must
be stated separately from timing, with its concrete consumer benefit. The original
full-source acceptance and remaining latency objective are not completed by this
unit's narrower checks.
