---
title: "Own Scene domains uniquely and commit only changed domains"
type: refactor
date: 2026-11-15
execution: code
parent_plan: docs/plans/2026-11-10-1234-refactor-format-depth-extension-plan.md
baseline: d54f6416c924254550ec0db406cdc2e8ba332246
assimp_reference: a79ff6bbce54d3e01186a918dc6374ed55317426
---

# Own Scene domains uniquely and commit only changed domains

## Decision

Make the actual mutable Scene the owner of its domain storage. Prepare changed domains and
independent evidence under the original operation, complete every fallible terminal step, then
replace only the changed domain owners and generation. Keep arbitrary-size numeric writes,
descriptor shifts, metadata remapping and validation before that fixed-size commit. Retire the
immutable-source edit's complete replacement Scene and its artificial sharing of unchanged
domains. Do not implement a second fast/trusted route, undo log, persistent overlay or proof
registry.

This implements the user's authorization to reassess ownership/accounting, permit breaking
interfaces and remove superseded pre-release protocols. Public Scene is not Clone; safe borrowed
views cannot survive the existing mutable edit call. Detached reports own their own facts/remaps,
not a Scene or its numerical fields. Hidden immutable-source edit forking is not a compatibility
requirement. Reports, source identities, precision, generation IDs, real invocation budgets,
first-cause precedence and cancellation remain requirements.

The performance target and complete U1–U9 scope are unchanged. Current official measurements
remain those of `a76a07f`. The [cross-format observation](../reviews/2026-11-15-cross-format-first-use.md)
locates shared first-use state, but does not price this representation. The earlier optional
empty-domain treatment and generic factory outlining are rejected historical experiments, not
components of this design. No latency improvement is presumed from fewer allocations or less code.

## Ownership boundaries

Fresh authoring still checks arbitrary input and constructs all actual domains. Domain owners
are inline invocation-attributed `RetainedStorage<T>` values rather than independently shared
heap headers. They retain their admitted Vec backing and destroy it before refunding attribution.
Actual numerical payloads and topology that need to be shared between prepared/source descriptor
owners retain the existing `SharedRetainedStorage<T>` mechanism and final-alias semantics. Source
payload sharing is independent of whether a complete domain header is shared.

Core's transaction retains an exclusive borrow of the exact Scene together with the original
operation. Short execution callbacks read that stored source. Prepared edits cannot independently
pair an operation with another Scene. Space resolution must occur through the same owner; do not
replace the source borrow with a copied generation or detached pointer certificate.

An edit candidate owns only changed domain storage and its complete evidence. Selected geometry
retains any necessary new field/directory/profile owners; unchanged node, spatial, appearance,
deformation and animation owners stay in the source. Space stages each actually changed domain
through its current checked writer. Identity/declaration-only changes keep unchanged numerical
owners. No existing allocation is tentatively grown or mutated to obtain this behavior.

All work proportional to input size finishes under bounded control before consuming completion.
Completion retains private candidate-origin checking, extension disposal, final control,
generation reservation, ledger completion and snapshot extraction. Only accepted output can
replace a fixed number of actual domain owners and issue the new Scene generation. Failed or
unchanged completion preserves the original Scene and generation. Retired owners are destroyed
after the new root is coherent, with the established payload/header/refund ordering.

The initial implementation may retain domain Vec headers inline in Scene. Inspect actual size,
release frames and existing one-MiB-stack tests; do not add a speculative heap shell or new
storage abstraction merely to make a public owner small. Any required containing allocation
must be admitted and fallible before terminal success, with the same exact source lifetime.

## Execution

1. Add an inline typed-storage factory to the existing output executor. Its preparation,
   admitted work, caught-panic ineligibility, sticky causes, actual capacity reconciliation and
   attribution rules are the same as shared storage. The shared adapter adds its actual heap
   header; inline binding adds none. Extract only the common existing protocol, with no backend
   trait or new policy. Keep the shared final-alias implementation unchanged.
2. Switch fresh domain owners, their Core read projections and builders to unique inline
   storage. Keep numerical/topology payload sharing. Remove zero-caller domain-sharing code.
3. Replace complete edit Scene construction with staged changed-domain results. Bind the actual
   mutable source and operation lexically; remove the hidden immutable fork/build-complete
   choreography and update Space resolution to that owner.
4. Migrate Postprocess, Core tests and independent callers to completion facts/evidence on the
   already updated Scene. Remove fabricated whole-Scene reconstruction counters if they no
   longer describe actual work; keep real target/remap facts and advance work vocabulary only
   for actual accounting changes.
5. Simplify retired production code and documentation. Qualify source ownership, atomic original
   Scene behavior, all final failure points, budget/last-alias lifetime, numeric/source depth,
   independent formats and packages. Stabilize source before complete timing/RSS. Retain only
   a complete coherent ownership replacement; no compatibility path remains.

Only the main thread runs Cargo, formatting or collection, serially with the root target.
Workers use disjoint write sets and do not operate the index. The preceding one-file private
fixed-capacity simplification is a separate measured unit and must not be credited as a win
for this replacement.

## Qualification and measurements

- Exercise last-alias storage and inline destruction/refund; initial capacity admission,
  actual capacity, failure and unwind retain their original ownership order.
- Cover Selected/Space, multiple targets, sparse/F32/F64, present-empty domains, descriptor
  shifts, named compaction, metadata/source identities and independent reports after Scene drop.
- Reject foreign candidates and preserve the original source through final cancellation,
  extension disposal, generation exhaustion, ledger or terminal snapshot failure. Include
  bounded cancellation during large construction, rather than moving it after success.
- Run the appropriate Core/Operation/Postprocess tests during integration, then the complete
  Rust1.95 workspace/consumer/doctest/strict-Clippy/fmt, actual package and independent-format
  campaign on frozen source. Do not let private fixture forks define a public Clone requirement.
- Price the original small Import/Prepare/Pipeline paths and the existing large/many-mesh
  controls with the same source path/profile/corpus/clocks and independent output checks.
  Report absolute medians and IQRs, including unchanged or worse paths. Finish with the original
  two 14-case/110-path rounds and five same-method RSS medians; keep the active goal unfinished
  while any required current result is missing or exceeds its stated gate.

## Status

Production owner migration, typed geometry/space completion and the Postprocess callers are
implemented and qualified. The [complete result](../reviews/2026-11-15-unique-scene-domains.md)
passes 2,880 workspace tests, independent consumers, strict checks and ten actual source archives.
Two 24-path paired rounds show zero repeated gains or regressions. Both complete 110-path rounds
preserve all outputs/precision and retain four repeated timing breaches; five same-method RSS
cases pass. Keep this as a coherent ownership/interface replacement, with no stable latency win.
The complete parent goal remains unfinished. Fresh construction owns
eleven inline domain headers. The edit delta has nine slots: appearance payloads and profile
sources have no edit consumer and remain in place. Canonical-byte admission counts each actual
data header once, excluding the surrounding retained-owner container. Scene grows from 96 to
1,928 inline bytes; one-MiB-stack tests pass in debug and all five Postprocess cases in release.
No containing heap shell is needed by this source.

The separate [fixed-table capacity unit](../reviews/2026-11-15-fixed-table-capacity.md) is committed
as `0f9ddbe`, with no repeated timing gain. Its frozen validation source is independent of this
replacement. Current-source validation rebuilt local packages after discovering Cargo's
reused test dependency records still addressed that previous source. The stale 353-test run is
excluded from this unit's qualification; new regression discovery and the rebuilt source provide
the replacement evidence. This source now has its own complete observations; `a76a07f` is the
preceding complete qualification. Follow-up analysis must price common first-use and the
format-local Grid128 gap before proposing another implementation.
