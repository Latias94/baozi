# Sparse selected geometry publication

Status: complete in `89ff7ea9`; current timing/RSS and actual package qualification complete.
Parent format-depth goal remains active. See the
[implementation and paired measurements](../reviews/2026-11-16-sparse-selected-publication.md)
and [current complete qualification](../reviews/2026-11-16-sparse-selected-qualification.md).

## Problem and scope

The measured selected-batch caller changes two three-corner primitives in
Scenes of 32/128/512 primitives. Current reconstruction work is N+8 and peak
live storage grows from 2,592 to 6,432 bytes, because selected retention copies
every primitive owner. The single-change route already avoids this directory.
This is a shared Core representation issue, independent of format parsing. It
does not explain the remaining one-primitive OBJ Prepare latency.

Use the existing uniquely owned `PrimitiveTable` directory for strict subsets.
Retain only actual changed primitive owners and their destination rows. Apply their swaps under
the original operation before terminal completion, using the same accounted
row buffer to hold displaced owners. A private RAII publication guard restores
every applied row on error, cancellation, generation rejection or unwind.
Assimp's direct mesh updates provide the useful representation precedent;
its deletion of the Scene on postprocess failure does not supply Baozi's
required restoration semantics.

## Complete ownership path

1. Planning, precision/source checks, changed profile relationships and owned
   outcome evidence remain before publication. No sibling owner is copied.
   Capacity admission covers actual changed-row records, new fields and
   numerical payloads. The one-change inline route remains allocation-free and
   reuses the first changed selection index already found by planning. When
   every primitive changes, build its actual complete final owner table using
   the existing `PrimitiveTableBuilder` and constant owner replacement; no
   unchanged sibling, sparse destination index or reversible row pass is needed.
2. The transaction checks the candidate's existing operation identity before
   applying any row. A foreign candidate follows the existing consuming
   rejection route without mutation or new action admission. No new identity,
   proof token, registry, executor or ledger is introduced.
3. The guard owns the original exclusive Scene borrow and the intact
   `StoreBuiltOutput<SceneTableChanges>`. A narrow mutable projection keeps its
   physical attribution attached. Each sparse row swap runs as actual work on
   the original executor. The applied prefix is advanced inside that action,
   immediately after its infallible owner swap. Cached statistics stay original
   while the Scene is exclusively hidden.
4. The same row record now holds the displaced original owner. On rejection or
   unwind, guard destruction swaps back exactly the applied prefix, without
   allocation, callbacks or another admission attempt. Restoration is cleanup;
   it cannot be cancelled midway. New candidate payloads drop before the
   original pending-root attribution. No original owner is destroyed before
   rollback becomes unnecessary.
5. The intact guard and evidence pass through the existing consuming
   `finish_output`. Terminal progress/control disposal, generation admission and
   accounting completion still precede accepted publication. Final failure
   drops the guard and restores the Scene. An apply-time runtime error first
   drops the guard/evidence, then completes that same operation without output
   and preserves its sticky detailed cause.
6. On accepted completion, the guard disarms restoration, unwraps its root,
   installs final cached statistics and the constant set of other changed
   domain owners, advances generation, then drops displaced owners. There is
   no new input-sized mutation loop after the final control gate. Space edits
   and complete changed coverage retain their real final whole-table representation.

The pending root's mutable projection and origin query belong to hidden
Operation/Core integration. Public parser, Scene and postprocess call shapes
stay unchanged. Revise the postprocess work vocabulary deliberately: actual
selected-row inspection/retention and sparse swap actions replace whole-Scene
owner-table copying. Do not keep dummy N-sized charges or old poll ordinals.

## Verification and decision

- Check exact original owner addresses, field bits, metadata and generation
  after partial apply denial, cancellation, final control/generation rejection,
  foreign-candidate rejection and unwind. Exercise two nonadjacent rows and a
  late target; retain the successful detached-evidence checks.
- Keep actual capacity failures, completed-work prefixes, physical payload
  release ordering and whole-space edit coverage. Replace private `Bulk` and
  256-shared-prefix expectations when their implementation disappears.
- Main thread alone runs focused Core/Operation/Postprocess nextest, then
  workspace/consumer/strict/fmt checks justified by the final diff. Agents edit
  disjoint files only and run no toolchain or collection.
- Rebuild the existing public selected-batch caller and compare the same
  32/128/512 one/two-selection inputs and an all-selected control with its
  prior-source caller under a
  paired protocol. Record exact work and bytes plus absolute latency/IQRs;
  source-level O(k) is not a claimed elapsed-time gain. Check original affected
  ordinary paths for regressions before retaining a performance claim.
  The refined candidate also includes 8,192-primitive one/two-selection cases
  to distinguish the measured directory growth from small-call timing spread;
  keep their original public output oracle and log failures without retrying
  under altered product limits.
- Do not relabel earlier 110-path/RSS/package qualification as new-source
  results. Keep the parent goal open until its original acceptance is met.

Delete selected strict-subset full-directory allocation/traversal, the single
changed-index rescan and obsolete private
representation assertions. Do not add an overlay lookup tree, generic undo
framework, alternative parser backend, extra ledger or global callback policy.

## First measured refinement

The first uniform multi-change candidate passes the 2,904-test workspace and
strict/consumer checks, and all 828 public scaling children pass their original
oracles. Two selected changes have reconstruction work 14 and operation peak
2,368 bytes at all three Scene sizes, versus old work N+8 and growing storage.
There is no qualifying repeated latency movement in either direction; IQRs
remain descriptive spread, not confidence intervals or equivalence proof.
Full changed coverage unnecessarily adds 2N real actions and 8N bytes compared
with the existing final-table representation. Refine only that case to reuse
the cheaper native final table. Keep the first source, binaries, observations
and decision under `sparse-selected-publication-20261116-*`; use a distinct
`sparse-selected-publication-dense-20261116-*` prefix for the refined candidate.
