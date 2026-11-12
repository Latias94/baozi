# Use fixed accounting roles through Scene edits

Postprocess now uses its actual three phases and four dimensions through the same direct operation
as Import. Core propagates those labels only through execution, reservations, snapshots and typed
errors. Scene tables, source lineage, edit plans, candidates and evidence readers remain independent
of accounting labels. `PostProcessDimension` is public for typed error inspection; the phases stay
private because no public product needs them.

The last production dynamic Store vocabulary is gone. This cut deletes `RuntimeKeys`, catalog and
domain ownership, vocabulary creation/translation failures, semantic key types, generic defaults,
encoding-only tests, and the newly single-field edit wrapper. `RetainedStoreSharePlan<D>` remains
because its two real Work roles still have callers. The assets error downcasts, independent/fuzz
consumers, current ADRs, crate READMEs and format onboarding use the fixed labels. The superseded
ADR 0042 remains an historical decision, rather than being rewritten to satisfy a string scan.

Actual responsibility wiring is unchanged: Planning/ScratchBytes owns staging and mappings;
Validation/ScratchBytes owns output scratch; Validation/SceneOutput owns the resulting tables;
Publication/OutcomeEvidence owns real edit evidence; Publication/ScratchBytes owns the terminal
snapshot. The original ledger, physical account, source publication and branded layout identities
remain. Equal labels do not authorize a foreign reservation or candidate. Work-action contract v15,
exact work/storage ceilings, original typed causes, cancellation/first-cause precedence, generation
and payload-before-lease release remain. There is no replacement catalog, second ledger or facade.

## Verification

Rust 1.95.0, normal parallelism, shared root target and serial commands:

- Workspace: 2,986 tests pass; six existing manual skips. Five retired catalog/encoding-only tests
  are removed and one real same-account/same-label foreign-candidate regression is added.
- Workspace doctests: 51 pass, including the explicit typed-label borrow and Send/Sync examples.
  The retired Store domain compile-fail example accounts for the reduction from 52.
- Operation's focused run: 338 tests and 21 doctests pass. Core and Postprocess all-target,
  all-feature checks pass.
- Assets: 142 tests pass with one existing skip. Scene: nine pass, including independent formats.
  Fuzz: 16 pass and all binaries compile.
- Strict all-target/all-feature workspace and consumer Clippy, root/fuzz format checks, ten actual
  package archives and extracted independent-format execution pass.

The final source hashes match all 887 frozen source/consumer inputs. The bounded source review
finds no reachable counterexample across role wiring, typed errors, source/account/ledger identity,
control, generation and physical release. Static review is separate from the actual checks above.
Machine-local receipts are `fixed-edit-roles-final-verification-1.json`,
`fixed-edit-roles-freeze-source.json` and `fixed-edit-roles-source-review.md` under the execution
artifact/state directories.

The first isolated builder attempt encountered an already absent deleted test file before invoking
Cargo. Its original 1,666 isolated source hashes and absence of added files were verified restored.
The local overlay deletion now tolerates an already absent file; the successful build again verifies
and restores only that isolated source. The main tree was never restored by the builder.

## Affected ordinary comparison

Reference is the ResourceReuse binary, SHA-256
`77a84683ec54a2886aded0f223a26f97c8cf91fbd5569330441df60cf8545e0e`. Candidate is
`fixed-edit-roles-baozi-probe`, SHA-256
`b72c6fc67d1b4db74abcb8db64dea241f6c7a476bed81e0fedfa34cadbb54390`.
Both use the same absolute isolated source path and release/ThinLTO/codegen-one/System/unwind
settings, complete endpoint clocks/output/lifetimes, corpus and pinned Assimp 6.0.6 F32/F64 controls.
The candidate manifest records actual input hashes and the dirty source cut based at `27c1396`.

Two comparisons each cover all 55 existing memory paths, with 20 retained fresh children after
three excluded warmups per series. The first campaign runs reference then candidate; the second
reverses order. Every status and analytic/precision check passes. The
[110-row affected export](2026-11-12-fixed-edit-roles-memory-lanes.csv) retains all medians, IQRs,
ratios and deltas.

There are **zero repeated gains and one initial repeated regression** under the rule requiring both
round deltas to exceed both endpoints' IQRs. Candidate breaches remain 19/55 and 18/55. Large OBJ
normal preparation rises from 1,194.167/1,197.458 us to 1,332.792/1,279.771 us, with deltas of
138.625/82.312 us. A single bounded reverse-order confirmation observes reference
1,201.709/1,222.730 us and candidate 1,254.813/1,256.062 us; these smaller 53.104/33.333 us deltas
are below both IQRs. It therefore does not repeat the IQR-qualified regression, but the nominal
increase remains in both confirmation rounds. No root cause or claim of regression-free performance
is inferred from an unchanged mathematical algorithm. This architectural cleanup has no qualified
speedup; the recorded large-OBJ movement is an unresolved limitation.

## Complete current-source qualification

Two complete rounds cover all existing 14 cases and 110 stage/input paths using the same 3+20
method, original precision checks, one-billion work ceiling and complete outputs. They have
**33 and 34 paths over 3x Assimp, with 32 repeated identities**. The
[220-row complete export](2026-11-12-fixed-edit-roles-full-lanes.csv) contains every timing result.
All statuses and semantic checks pass. This is the current source's complete result; the prior
Selected source's 35/34 result is not relabeled.

Five separate Darwin whole-child RSS cases use the existing same-method three-child median.
They all pass the 3x criterion:

| Case | Baozi bytes | Assimp bytes | Ratio |
| --- | ---: | ---: | ---: |
| `obj-repeated-16384` | 17,252,352 | 26,869,760 | 0.642 |
| `obj-grid-128` | 29,065,216 | 38,010,880 | 0.765 |
| `gltf-shared-32` | 5,570,560 | 3,047,424 | 1.828 |
| `ply-f64-neighbors` | 4,210,688 | 4,456,448 | 0.945 |
| `stl-repeated-1024` | 4,538,368 | 2,818,048 | 1.610 |

The source/API cleanup and its behavior/package qualification are complete. Absolute timing
acceptance remains open. The next change needs to remove a priced product responsibility or real
execution loop; the number of deleted lines, lower RSS and isolated subspans do not establish the
missing latency gain. No async runtime, prewarming, shifted clock or omitted output satisfies the
existing target. Raw reports and build/source manifests use `fixed-edit-roles-*` under
`target/review/format-depth-execution/`.
