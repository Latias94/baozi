# One current unpublished v1 contract

Baozi has not been released. Its own draft protocol identifiers now describe
one current implementation at v1 instead of accumulating internal development
iterations. The selected-edit profile writer also owns metadata membership
without a duplicate post-write traversal. These are interface and responsibility
simplifications; neither version labels nor the earlier neutral timing result
establish a principal performance repair.

Accepted runtime is `9ab19e50078ea60afb0964cf6c9b87e48381a9fb`, based on
`1e94bbb1829de5e6285442230086fb2d63031f4c` / previous runtime `01e64d42`.
Assimp remains 6.0.6 at
`a79ff6bbce54d3e01186a918dc6374ed55317426`. The
[v1 plan](../plans/2026-11-17-unpublished-v1-contracts-plan.md) records the user's
explicit unpublished-contract decision; the
[receiving-profile plan](../plans/2026-11-17-receiving-profile-membership-plan.md)
records the separate shared-edit deletion.

## Current contracts

| Producer or protocol | Current identity |
| --- | --- |
| Public preparation work evidence | `typed-scene-preparation-actions/v1` |
| Manual normal-kernel work counts | `bounded-normal-actions/v1` |
| Manual normal-kernel diagnostic JSON | `baozi-normal-kernel-diagnostic/v1` |
| Manual empty-action diagnostic JSON | `baozi-observed-unit-diagnostic/v1` |
| Scale probe output | `baozi-scale-probe/v1` |
| Canonical Scene snapshot | `baozi.canonical-scene.snapshot`, revision 1, `sha256` |
| Native runtime/repository dependency-closure baselines | Separate schemas, each revision 1 |

Kernel counters exclude selection, Scene construction, metadata and result
evidence. They remain a separate subject from public preparation work even
though both identifiers end in v1. There is no invented numerical conversion.
The manual empty-action workload retains its actual fixed action count and
reports `fixed-empty-actions` as its basis.

Current producers, test expectations and independent Scene/Assets/fuzz
consumers use these identities directly. The bounded current-source search of
crates, scripts, tools and fuzz finds no retained earlier-output decoder,
version alias or migration branch to remove. No replacement compatibility
reader, version registry or verification framework is added.

Current authoritative ADRs, reader/onboarding/CI guidance, scale policy and
crate/application READMEs describe current behavior. They no longer narrate
successive internal work revisions, retired source/projection/edit-root
protocols or a nonexistent semantic catalog revision. ADR 0006 explicitly
requires in-place draft evolution and atomic caller/vector updates.

Cargo package versions remain `0.1.0`; v1 is not an assertion of a SemVer
`1.0.0` release. glTF 2.0, GLB 2, Assimp, Rust, dependency identities, Cargo
lockfile formats and third-party/source-owner schema versions keep their real
meanings. Snapshot field tags and live resource-graph change counters are not
protocol versions and are unchanged.

## Removed duplicate responsibility

The [current responsibility audit](2026-11-17-current-responsibility-audit.md)
identifies the selected profile rewrite as a complete shared cut.
`ProfileStateRewrite::build_state` maps each metadata owner, checks the actual
destination entity/attribute membership or unchanged source-table bound, then
pushes the retained row. The removed post-write traversal repeated those predicates.

The change removes `validate_selected_relations`, the private profile `relations`
module, its sole invariant error and its three traversal-only tests. Surviving
staging is folded into `construct_scene_edit`, returning the real `StoreRuntimeError`.
The existing published-table helper checks actual entity/attribute/source
membership without invoking a retired production API. Existing literal metadata,
source JSON/F64, payload compaction, lifetime and failed-edit assertions remain.

Fresh profile construction and Import's actual Validate/DraftBuilt boundary are
unchanged. Other domains retain their unique cross-table obligations. There is
no dummy action or poll for the deleted traversal and no change to operation
terminal-cause precedence, final control, generation or rollback.

## Independent snapshot vectors

Python independently hashes the complete handwritten single-TRS, matrix-child,
spatial, generic-metadata, point-geometry and OBJ transcripts. Every old literal
SHA-256 is checked before changing only the little-endian u32 schema revision
at bytes 40..44. The new literal digests derive from those handwritten bytes,
without calling the production encoder. All remaining bytes and complete
transcript lengths stay fixed: 604, 736, 743, 1,699, 1,230 and 1,419 respectively.

The existing Rust tests retain complete byte-for-byte transcript and literal
digest assertions. Arbitrary external tangent/source schema versions remain in
their fixtures to prove that those distinct facts are still preserved.
The machine-local `draft-v1-20261117-independent-snapshot-goldens.json` records
the six old/new hashes and independent derivation.

## Verification and measurements

Final v1 source passes all eleven sequential checks: **2,908 workspace tests /
six existing skips**, strict workspace all-target/all-feature Clippy, **29
doctests**, Assets **145 / one skip**, independent Scene consumer **10** with
all four formats, fuzz library **16**, every fuzz binary check, strict fuzz
Clippy and both format checks. All 944 frozen verification inputs remain exact.
The existing six snapshot vector tests pass their complete transcript and
literal digest assertions. The three removed tests belonged solely to the
retired traversal; the previous workspace total was 2,911.

Normal Rust 1.95.0 candidate SHA-256 is
`4f9b93811f96a3c12a2a8fc30b11ce8b583c0d0a34a6fed47fcd38ecc9f77a63`,
5,408,992 bytes, from 1,012 build inputs with the two deleted modules absent.
Use the unchanged O3/ThinLTO/one-codegen-unit/System/unwind recipe and the same
absolute isolated build location. After building, restore all 1,011 original
isolation inputs, leaving production untouched. All agents and other toolchain/
collection jobs have ended before measurement.

Two reversed original32 memory comparisons against accepted normal `66336865`
retain **zero qualifying gains and zero qualifying regressions**. Qualification
requires the same direction in both rounds, at least one microsecond each, and
a difference exceeding both samples' IQRs. This is not an equivalence result.
The [64-row paired export](2026-11-17-unpublished-v1-paired.csv) retains absolute
medians, dispersions, both same-round Assimp controls and every nominal change.
Do not attribute a difference in the combined source treatment to version
labels or to the removed selected metadata stage alone.

Both complete original14-case/110-path rounds pass all analytical, source-width,
precision and model oracles. Each lane/engine retains twenty successful fresh
children after three excluded pairs, with the original AB/BA order and clocks.
The [220-row full export](2026-11-17-unpublished-v1-complete-lanes.csv) includes
all file/memory paths and both engines' medians/IQRs. The counts above 3x are
**3 / 4**, with the same three identities repeating. Counts above 1.2x are
**45 / 43**, with forty-three repeating. Neither timing target is met.

Actual microseconds, round one / round two:

| Original endpoint | Baozi | Assimp 6.0.6 |
| --- | ---: | ---: |
| OBJ1 Prepare, file | 34.3340 / 31.7080 | 5.1670 / 5.1455 |
| OBJ1 Prepare, memory | 34.8750 / 35.0000 | 4.6455 / 4.9790 |
| STL1 Import, memory | 72.2295 / 72.2500 | 17.9375 / 18.0835 |
| STL1024 Import, memory | 86.2500 / 90.9165 | 41.4165 / 41.7495 |
| GLB32 Import, memory | 281.2080 / 295.6045 | 157.5000 / 163.9375 |
| Grid128 Pipeline, memory | 10,468.6040 / 10,407.6670 | 8,709.6250 / 8,674.3130 |
| OBJ16384 Extract, memory | 42.3540 / 42.0000 | 177.3125 / 179.2285 |

Round two also retains STL1 memory Extract at **1.7495 versus 0.5625
microseconds**, 3.1102x; it is not discarded as a short-call exception.

All five same-method Darwin whole-child RSS medians are below 3x. Each engine/
case retains three successful fresh children, independently of ordinary timing.
The [byte export](2026-11-17-unpublished-v1-rss.csv) preserves exact values.
These are whole-child peaks, including setup and observation, not import-only
or live ledger memory.

| Original case | Baozi MiB | Assimp MiB | Ratio |
| --- | ---: | ---: | ---: |
| OBJ16384 | 14.953125 | 25.640625 | 0.583181 |
| Grid128 | 24.265625 | 36.328125 | 0.667957 |
| GLB32 | 4.656250 | 2.906250 | 1.602151 |
| PLY F64 neighbors | 3.578125 | 4.265625 | 0.838828 |
| STL1024 | 3.656250 | 2.687500 | 1.360465 |

Actual package qualification runs on clean accepted `9ab19e50`:
`python3 scripts/check_packages.py --toolchain 1.95.0 --offline --gltf-conformance`.
It exits zero. All twelve feature configurations build and execute from the
staged registry, the independent external-format suite passes eight tests, and
direct glTF conformance passes eight with one existing export-only skip.
Opening all ten actual `.crate` archives verifies their exact complete Rust
member sets and bytes against the checkout: **442 members**, with both retired
modules absent. No workspace-only packageability inference is used.

All **1,068 distinct ordinary/verification inputs** match their frozen bytes and
actual Git blobs at the accepted commit. Original dirty-build metadata remains
unchanged; `draft-v1-20261117-accepted-source-association.json` records the later
exact commit association. Archive verification and actual consumer output are
retained in the same prefix's package/verification receipts. There is no push,
PR or package publication. No new sanitizer campaign is claimed; the earlier
512-run sanitizer result belongs to `01e64d42`.

Before the user's v1 correction, the uncommitted profile-only candidate
`a792f6d1` completed two reversed original32 comparisons with zero qualifying
gains and zero qualifying regressions. Both original110 rounds pass their
oracles but retain three paths above 3x each. No RSS campaign is run for that
superseded identity. Its raw data remains under
`receiving-profile-membership-20261117-*`; this is historical evidence, not
final v1 qualification or an isolated price for the deleted traversal.

Machine-local `draft-v1-20261117-*` retains the current freezes, actual checks,
normal build/restoration, recipe associations and original raw collector data.
Historical source-qualified reports retain their original values and identities.
Resetting a draft label does not make old snapshot bytes or work counts
interchangeable across commits. The parent performance goal remains active.
