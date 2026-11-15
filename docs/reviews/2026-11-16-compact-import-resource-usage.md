# Finish Import with the resource facts applications use

Import and edits now complete through one scalar resource path. Import no longer allocates,
fills, binds or retains a numerical row for every internal dimension merely to publish a report.
The live operation keeps the same real work/storage rows, configured limits, original typed
failures, control, generation and allocation lifetime. This follows the product-necessity audit
in the [current cause report](2026-11-16-current-root-cause-audit.md), not a claim that numerical
export explains the principal small-model difference.

The [implementation plan](../plans/2026-11-16-compact-import-resource-usage-plan.md) replaces
the prerelease interface rather than keeping an optional full-report backend. The ordinary
reference is `36f0557aea9f96169884053d4742e26e019604fe`, binary SHA-256
`7ec0607139d037a434369a317533e0a3af89b9c13bbd29b5d4156cbcb843c03e`.
All 606 recorded runtime inputs match that revision exactly. Its new plan was the only untracked
file when the reference was captured; the manifest records that document-only dirty state.

## One result and one numerical completion

`ImportReport`, `ImportEvidence` and `ImportFailure` expose `resource_usage()` returning
`ImportResourceUsage`. It contains the original invocation's peak live capacity, scratch peak,
attempted general work, host-observed completed general work and terminal cause. Parser work
admissions are not observations that an arbitrary parser body completed. The summary is an
inline value, with no reservation, shared owner or deferred numerical lookup.

Remove `ImportLedgerSnapshot`, `ImportDimensionSnapshot`, `LedgerSnapshot`, `DimensionSnapshot`
and `ledger()`, without aliases. Actual domain labels remain in detailed limit errors.
`DirectStoreFinished<T, G>` always carries `StoreResourceUsage`; the sole `finish_output` and
`finish_without_output` share the original finish implementation. Core's fresh completion and
edit completion both use those actual scalar facts. Delete terminal dimension staging, its
allocation/admission/projection/binding, the terminal-storage field and custom cleanup used only
by it, the full/scalar constructor distinction and resource-export callback.

Actual work/storage consistency, pending work, administrative/progress coverage and attribution
still govern completion. Rename shape failures to describe real state rather than removed
snapshot buffers. Scalar extraction precedes destruction of the original coordinator, which
precedes exposure of weakly attributed owners. A rejected changed edit keeps its original Scene.
Startup and local finalization failures retain their original typed error, without a fabricated
normal zero summary. Semantic resources, source/precision, detection, diagnostics, loss facts,
Validate/DraftBuilt and original/late-control ownership remain with the same concrete owners.

The asset application retains work and capacity telemetry from the compact result. Its unused
successful-open metric is removed; acquired resource count is not relabelled as backend opens.
The ordinary comparator changes only its work getter. Its inputs, original clocks, normal policy,
fields and analytical/precision validators do not change.

## Tests follow actual effects

Internal numerical-snapshot shape, backing capacity and Scene/snapshot drop-order fixtures are
removed with their product. Physical payload lifetime, last alias, cross-thread destruction,
payload-before-refund, caught panic, exact work/byte limits and failure publication tests remain.
All 214 changed Import integration cases, 44 OBJ limit cases and seven PLY limit cases remain.

The old parser `DecodeWork.consumed == 0` assertions were not observations of scanning; parser
admission never completes that row. The replacement tests use detailed value/limit errors,
existing physical source/read/scan probes and error-input sentinels to locate actual cancellation
frontiers. STL facet scanning now directly arms cancellation after the first physical batch;
the color-field limit rejects before any numeric source read. No full numerical test directory
is reconstructed.

A required semantic failure before any dependency request is tested with a real zero reference
budget and its original specific format error. Premature dependency resolution would select a
different typed budget cause. Ordinary sidecar tests retain their normal budgets. Tests for
dependency-policy rejection explicitly restore their reference allowance. No `ImportFailure`
resource-result interface is invented to imitate the removed telemetry.

## Integration findings and qualification

The first three-layer all-target check passes. The initial 1,436-case Operation/Core/Import run
has 1,434 passes/four skips and two stale Core assumptions: empty operations formerly had a
positive snapshot-storage peak, and zero-byte construction formerly failed while starting its
snapshot owner. Empty foreign operations now report a real zero peak. Zero-byte construction
can start, then rejects at its first real allocation, with no Scene and zero admitted peak.
Both corrected cases pass targeted execution. Workspace libraries compile; STL/Postprocess's
442 tests/two skips and the independent Scene consumer's ten tests pass.

The bounded independent review confirms two migration errors: consumer tests attempted to call
nonexistent failure `resources()`, and a Scene assertion referenced a removed local work variable.
The former migrates to actual effects/budget sentinels; the latter uses the same compact work
facts. Review found no confirmed production defect in its inspected completion paths. Its original
receipt remains unchanged; the final executed workspace and both consumers close these findings.
Two additional fixture
compile errors are fixed: an external nonexhaustive configuration literal and an unsupported guard
pattern spelling. No production check is weakened to satisfy them.

The first complete workspace run passes compilation and 2,898 of 2,900 tests, with six skips.
Both failures are new cancellation-calibration assumptions. Base64's invalid-byte sentinel reaches
the actual decoder and returns its specific `InvalidReference`, rather than `InvalidDocument`.
The escaped-key reader attempts the real remaining document length, 4,622 bytes, rather than a
second complete 4,096-byte block. Preserve that precise typed value. To locate cancellation within
the unknown object's key scan, use invalid UTF-8 sentinels at its first and last escaped keys,
check their actual byte offsets and cancel between the observed boundaries. The same cancellation
precedes the later sentinel failure. Both focused cases pass after these fixture corrections.
The failed receipts remain intact; no parser algorithm changes to satisfy either case.

The next complete workspace run passes all 2,900 tests with six skips; all 29 doctests pass.
Strict checking then finds ten explicit test `drop` calls on results that no longer own any
destructible storage. Delete those no-op calls in three Core test files; do not suppress the lint
or change production behavior. Final strict workspace/all-target checks pass, as do Assets
145/one skip, Scene ten, strict checks for both independent consumers, fuzz sixteen plus all
binary checks, formatting and diff checks. The full test run precedes only this no-op test cleanup;
the later strict check compiles the final tests. All 937 final Rust/manifest/lock inputs are frozen.

Package qualification passes: ten actual archives contain all 441 expected Rust source members
with exact bytes. Twelve feature consumers build and execute; eight independent-format tests
and eight glTF conformance tests/one skip pass. All 937 frozen inputs remain exact after builds
and collection. The separate findings-closure receipt records executed C1/C2 resolution without
altering the independent review. No production snapshot type, alternate constructor or duplicate
completion entry remains in crates, consumers or fuzz.

## Ordinary performance

The ordinary candidate is the frozen compact-result change over `36f0557`, SHA-256
`8a4790b8ff2ae1d18409c7e2ce6251a9e9e04356cf9c39d634fe7089c0fbaffb`, 5,772,288 bytes.
Its 606 recorded runtime inputs match before and after building. Reference is the original
5,792,816-byte binary identified above. Both use Rust 1.95.0, opt-level 3, ThinLTO, one codegen
unit, System and unwind. Assimp remains 6.0.6 at
`a79ff6bbce54d3e01186a918dc6374ed55317426`, with the original separate F64 PLY control.

Two reversed comparisons of 32 original memory endpoints establish **zero repeated gains and
zero repeated regressions**. Each path/engine excludes three fresh children and retains twenty.
Round one runs reference then candidate; round two reverses that order. A repeated change must
exceed both variants' IQRs in the same direction in both rounds. All original analytical/precision
validators pass; no agent, build, test, profiler or other timed worker overlaps collection.

| Paired memory endpoint, us | Reference R1/R2 | Candidate R1/R2 | Candidate Assimp R1/R2 |
| --- | ---: | ---: | ---: |
| OBJ1 Prepare | 37.1460 / 37.8745 | 37.4585 / 38.0415 | 5.0415 / 5.5625 |
| STL1 Import | 106.8330 / 86.3955 | 90.2915 / 87.0840 | 15.5415 / 16.9795 |
| GLB32 Import | 354.3955 / 341.8960 | 320.3750 / 343.3955 | 161.4580 / 168.3960 |
| Grid128 Pipeline | 10602.9370 / 10665.4170 | 10506.1670 / 10551.8125 | 8707.2710 / 8675.6880 |

The [64-row paired export](2026-11-16-compact-import-usage-memory.csv) retains every absolute
median, IQR, delta and decision. A lower first-round STL/GLB median is not a stable improvement.
Retain this reduction for its simpler product and ownership; it does not repair the main latency
difference.

Both complete original 14-case/110-path rounds pass all oracles. Each has 47 paths above 1.2x,
46 repeated. Four/three paths exceed 3x, with three repeated identities: OBJ1 Prepare in file and
memory, and STL1 memory Import. STL1 memory Extract crosses only in round one. Threshold crossings
are separate from the paired stability decision.

| Complete memory endpoint, us | Baozi R1/R2 | Assimp R1/R2 |
| --- | ---: | ---: |
| OBJ1 Prepare | 38.2505 / 39.6875 | 5.5205 / 5.7090 |
| STL1 Import | 88.6665 / 96.3960 | 18.3545 / 16.6875 |
| STL1 Pipeline | 115.6875 / 111.1460 | 40.3130 / 43.9585 |
| Grid128 Pipeline | 10440.1875 / 10568.6045 | 8740.5630 / 8830.2290 |
| GLB32 Import | 325.1460 / 337.8330 | 157.0625 / 162.3750 |
| GLB32 Extract | 6.8540 / 6.7920 | 6.2290 / 6.0625 |
| OBJ16384 Extract | 42.9585 / 42.9585 | 187.4375 / 185.0005 |

The [220-row complete export](2026-11-16-compact-import-usage-complete.csv) preserves all
absolute medians and IQRs. Grid128 is approximately 1.194/1.197x in these rounds; that observation
does not qualify every workload or prove a gain against preceding source. The historical
OBJ16384 Extract regression has not received a specific causal fix. Its lower current absolute
values likewise cannot be attributed to this change from the neutral matched comparison.

All five original same-method Darwin whole-child RSS cases remain below 3x. GLB32 and STL1024
remain above 1.2x. These process peaks are separate from invocation-attributed capacity.

| Whole-child RSS | Baozi median bytes | Assimp median bytes | Ratio |
| --- | ---: | ---: | ---: |
| OBJ16384 | 15974400 | 26853376 | 0.595 |
| Grid128 | 25673728 | 38060032 | 0.675 |
| GLB32 | 5160960 | 3047424 | 1.694 |
| PLY F64 neighbors | 3997696 | 4456448 | 0.897 |
| STL1024 | 4063232 | 2818048 | 1.442 |

The [five-row RSS export](2026-11-16-compact-import-usage-rss.csv) includes median bytes and
IQRs. Machine-local `compact-import-usage-20261116-*` retains original red/green, source, package,
build and child measurement receipts. The source remains exact after collection. The original
parent timing goal and 1.2x aspiration remain unfinished.
