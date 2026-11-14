---
title: "Bound storage per invocation and remove persistent quota accounts"
type: refactor
date: 2026-11-15
execution: code
parent_plan: docs/plans/2026-11-10-1234-refactor-format-depth-extension-plan.md
baseline: 0be051c
assimp_reference: a79ff6bbce54d3e01186a918dc6374ed55317426
---

# Bound storage per invocation and remove persistent quota accounts

## Decision

An import owns its input/entity/byte/work limits. An edit owns its independently configured
work and simultaneous new-storage budget. Published Scenes and reports do not inherit a
persistent quota account from the original import. Multiple completed results can together
exceed any one invocation's budget; aggregate application retention is no longer a Baozi
resource guarantee.

The user explicitly authorizes re-evaluating accounts, session binding, validation and terminal
audits, breaking their contracts, and deleting obsolete implementations before release. This
decision replaces the persistent-account portions of the ordinary-session plan and ADRs as the
corresponding implementation lands. It preserves real invocation budget enforcement. No
unlimited dummy account, compatibility backend, fast/trusted mode, new source registry, or
application retention manager replaces the removed mechanism.

Performance remains a diagnostic for design quality. Report absolute Baozi/Assimp medians and
dispersion, including the user's 1.2x aspiration; do not claim a speedup from removed code or
weaken a workload to achieve a ratio. Assimp's synchronous import/owned Scene model informs the
ownership boundary. Baozi retains its explicit precision, immutable sharing, independent
reports, limits and cancellation where they serve actual callers.

## Evidence

The [shared storage lifetime report](../reviews/2026-11-15-shared-storage-budget-lifetime.md)
records three executed public-API reproductions on `2a507d7`:

| Behavior | Measured observation |
| --- | --- |
| Plan-family account cap | 1,024 retained Scenes succeed; attempts 1,025 and 1,026 fail during initialization; dropping one restores admission. |
| Inherited import quota | A 32,768-byte import cap, 18,567-byte import peak, and 229 retained edit reports lead to a 32,801-byte physical request refusal despite ample independent edit budgets. Releasing reports restores the same edit at a 1,736-byte invocation peak and 39 actions. |
| Active shared alias | Dropping the original handle refunds 4,176 operation bytes while its backing remains live through an alias, admitting a second backing under the same limit. |

The alias bug is independently fixed in `0be051c` with a failing-then-passing actual-operation
regression and 259 passing Operation tests. Its one attribution now follows the allocation.
Preserve that correction throughout this migration. The other two observations expose a
product-policy mismatch; they do not establish how much latency account removal will save.

The preceding fully qualified runtime is `2a507d7`, documented in the
[Space checked-write report](../reviews/2026-11-15-space-checked-writes.md). Its Space caller
cuts Grid128 from 5,705.750/5,732.688 to 2,698.896/2,683.688 us, with exact snapshots unchanged.
Original ordinary Import/Prepare/Pipeline controls have no repeated change. Two complete
110-path rounds still contain 16 paths above 3x in each round; small first-use latency remains
an unresolved, separate attribution question.

## One resource and ownership model

Operation retains the original invocation ledger, work, poll debt, first trusted cause and
live reservation. Shared allocations own one attribution through their final actual alias;
inline storage destroys its payload before attribution. Fallible shared headers retain the
existing final-owner release order: free header, destroy payload, refund. Actual capacity is
admitted before allocation and reconciled against its original envelope. No current-live budget
becomes a cumulative allocation budget. Published storage retains no strong ledger/control edge.

Core owns the real source borrow and the original edit operation together from startup through
completion in its existing transaction. It supplies the actual source to private checked
writers; callers cannot independently substitute a second source at build time. Keep the
private candidate's original `LedgerIdentity`, opaque Core generation issuance and actual
plan/source checks. Operation remains independent of Core. Unchanged/error completion releases
the borrow without replacing the original Scene; changed success constructs the complete
report and performs one root swap.

Remove persistent account factories, their 1,024 slots, physical byte/allocation counters,
leases, account membership, publication lineage IDs and associated errors. Keep byte-capacity
plans and actual returned capacity checks. Allocation counts that exist only for the retired
physical quota disappear from constructors and builders rather than being passed and ignored.

Public resource reports retain invocation peaks and attempted/completed work. Remove frozen
terminal live/reservation/administrative audits and publication/evidence-member count mirrors.
Actual result dispositions, generations, semantic reports and remap lengths express their own
facts. Private current-live, quiescence and evidence backing state remain where required for
real admission and cleanup. Removing an audit accessor alone does not remove that responsibility.

## Execution and write ownership

1. **Complete:** fix final-alias attribution independently, `0be051c`.
2. **Operation:** replace physical storage/account/lineage with allocation-bound invocation
   owners. `DirectStoreOperation::try_new(control, limits, policy)` is the sole constructor;
   output completion returns `(payload, generation)`. Sharing checkpoints and clones the real
   immutable allocation. Reserve methods take bytes; builders return payload and actual bytes.
   Binding a valid reservation is infallible. Remove dead account-only wrappers and tests.
3. **Core and edit callers:** evolve the existing source-bound transaction to own the operation;
   migrate Import, Postprocess, all four formats and actual independent consumers to the same
   signatures. Remove independently pairable source/operation build inputs and Scene lineage.
4. **Observations:** remove terminal implementation audits, count mirrors, their capture plumbing
   and obsolete assertions. Preserve actual semantic/remap checks and all private admission
   state still needed. Do not preserve old policy through test fixtures or a hidden adapter.
5. **Qualification and measurement:** check actual live/last-alias reuse, header allocation denial,
   capacity reconciliation, concurrent last drops, weak ledger lifetime, foreign candidate
   rejection, source ownership, cancellation, first cause and original-Scene failure recovery.
   Run current affected tests/lints, then stabilize and qualify the complete integrated source,
   independent formats, actual archives, unchanged semantic snapshots and matched timing/RSS.
   Export numbers and commit precise completed units; no push or publication.

Use disjoint crate write sets for implementation workers. Only the main thread runs Cargo,
formatting and collectors, serially with shared target. A read-only design worker determines
exact Core/Postprocess ownership signatures while the main thread completes the immediate
storage fix. Do not repeatedly re-run full qualification while source is still migrating.

## Acceptance

- One public plan can retain more than 1,024 successful results without a factory-slot refusal.
  Repeated edits under their own valid budgets do not fail against the original import quota.
- Live aliases cannot recover operation budget early. Discarded output returns usable budget
  only after final backing/header destruction, without a retained strong ledger or new registry.
- Malformed data, precision/source errors, real work/storage limits, cancellation and generation
  failures preserve typed causes and atomic original Scene behavior. Requested remains
  provisional; the first trusted Control/Ledger/ProductGraph failure keeps existing precedence.
- Built-in and independent formats use one ordinary host path; source and candidate ownership
  remain sealed and extensible without account configuration.
- Removed policy/API names, compatibility implementations and stale normative claims have no
  active consumers. Historical performance reports remain source-specific historical evidence.
- Verification and matched comparisons identify the exact current source/binary. Report both
  improvements and non-improvements; small-model first-use remains open until independently
  explained or measured away.

## Completed implementation and measured outcome

All five execution steps are implemented and qualified. The
[resource-contract report](../reviews/2026-11-15-invocation-local-storage.md) records the actual
API replacement, 1,026 retained Scenes, 512 independently budgeted retained edit reports, final
alias lifetime, complete consumer/package checks and source fingerprints. Workspace nextest
passes 2,873 tests with six skips; strict checks, 29 docs, independent consumers and ten actual
archives with 439 exact Rust source members pass. The installed Rust 1.100 library lint also
passes; Rust 1.95 remains the unchanged timing reference.

Two paired 24-path Import/Prepare/Pipeline rounds establish no repeated gain or regression.
Two additional paired 28-path extraction rounds establish 18 repeated gains and no regression.
The latter comparison includes the independent `0be051c` alias correction; extraction executes
no accounting lock, so no account-lock speedup is inferred. Separate layout/cold-state causes
remain unisolated.

The current ordinary binary is `37e26e16a6e23a633a81d8e60cbb7fed5b41c0d05528503074f6c729beb75bda`.
Both complete 110-path rounds pass all oracles, with 38/40 paths above 1.2x and 4/6 above 3x,
four identities repeated. OBJ1 memory Prepare is 42.396/41.104 us versus 5.333/5.0625 us;
STL1 memory Import is 84.771/77.188 us versus 14.729/17.021 us. All five same-method whole-child
RSS comparisons satisfy the active ceiling. This resource unit is complete; the parent goal
remains active for the unresolved current timing paths and their actual design causes.
