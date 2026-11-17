# Remove two unused integration capabilities

Remove the borrowed storage-observation tokens and the executor-owned byte
allocation factory. Repository consumers of both capabilities were exclusively
tests and their adapters. Production Import, Core construction, postprocessing,
formats and the independent format fixture already use their actual storage
owners and the existing reservation services.

This is an authorized removal of unpublished APIs. All Baozi-owned contracts
remain v1; there is no deprecated alias, replacement observation token or
alternate allocator.

## Complete deletion cuts

`StoreStorageObservation` and private `LedgerStorageObservation` represented
a positional, invocation-branded scalar read. Remove both representations,
issuance, reading, the hidden public integration export and Import's test-only
forwarders. Tests now read the existing
`dimension_state(...).live_bytes()` on the same original context. Neither
physical ownership nor storage accounting moves into a new mechanism.

`StoreInvocation::allocate_bytes` was a separate Vec factory with its own
admission, allocation, capacity reconciliation and polling sequence. Remove
the whole method, its sole private error helper and its obsolete comment.
The shared reservation, resize, binding and real owning-layer allocation
implementations retain their production consumers and remain intact.

The factory's eleven test setup sites now bind fixed payloads through the
existing ordinary reservation API. Their charged quantities remain 4, 8 or
64 bytes as appropriate. Tests of the removed convenience API's empty Vec or
allocator capacity become checks of the bound payload; their real lifetime,
resource and publication assertions remain.

## Retain behavior at its actual owner

The Import destructor tests still observe their charge while payload elements
are being destroyed and require baseline usage afterward. Consumption, failed
iteration, panic cleanup and the deliberate early-refund negative test retain
their assertions. One MeteredVec destructor test moves into `scope::tests`,
where the existing private context and drop probe are directly available.
No public test probe or new test framework is introduced.

Core's outstanding-scratch rejection still precedes generation admission,
rolls back every staged row and leaves the original Scene unchanged before
and after scratch release. Operation's escaped-scratch tests retain the
original physical owner after ordinary failure or unwind, then verify release
when that owner drops. Exact-budget, one-byte-short, pre-allocation denial,
retained shape, cancellation and source-generation checks remain.

The common numerical owner, physical reservations, error precedence, progress,
remaining-work policy, final control and publication paths are unchanged.
The cut spans eighteen existing source/test files and adds no dependency.

## Verification

Both implementation agents close before the parent runs the toolchain
serially in the root target with Rust 1.95.0:

- Workspace all-features nextest: **2,917 passed, six existing skips**.
- Workspace all-features doctests: **29 passed**.
- Workspace all-target/all-feature Clippy with `-D warnings`: pass.
- Workspace formatting and diff checks: pass.

The nextest log explicitly retains the destructor-before-refund canaries,
MeteredVec destruction, sparse-edit rollback before generation, escaped
scratch after failure/unwind and long-payload cancellation tests.
The maintained source and consumer search finds no remaining reference to
either deleted capability; maintained ADR/model/onboarding documentation
requires no removed-name migration.

The first strict check detects the now-unused root `CapacityPlan` import.
Remove only that import and rerun strict checks across every target. The
nextest/doctest source freeze and the final freeze differ only in that
unused import; reconstructing the earlier bytes matches their recorded hash.
All other 1,072 frozen inputs remain unchanged. The final strict, formatting
and diff results retain the final source identity; the preceding runtime
results are not relabeled as a second test run.

Machine-local `unused-operation-capabilities-20261117-*` retains both source
freezes, exact commands, the initial lint failure, successful retry and
behavioral canary evidence. The bounded consumer audit and parent diff review
are distinct from those executed tests. No additional testing framework,
compatibility route or whole-repository dead-code analyzer is introduced.

## Performance boundary

These deleted capabilities have no production callers. No latency, memory,
instruction or page saving is inferred from their removal, and no new
comparison campaign is run merely for deleting them.

The separate [inline session-state trial](2026-11-17-inline-import-state.md)
is retired with zero stable ordinary gains or regressions. Its current
accepted-reference subset belongs to `3adb4e2d`. The last complete
110-path/RSS/archive authority remains
[`b5ab4949`](2026-11-17-semantic-attributes-qualification.md), with small OBJ
Prepare and STL Import differences unresolved. This cleanup does not close
the parent goal.
