---
title: "Keep a shared allocation's budget until its final alias dies"
date: 2026-11-15
type: correctness
baseline: 2a507d7f65da1d2b4f1fa7db2150f4f1436402e2
---

# Keep a shared allocation's budget until its final alias dies

The nameable backend `try_share_storage` can share storage created during the current
operation, even though Core's current closed writers share fields from the prior published
Scene. Its physical account check does not restrict sharing to that prior Scene's inventory.
The original handle owned the operation attribution; its alias owned only the shared allocation.
Dropping the original handle refunded live bytes while the alias still owned that allocation.

## Reproduction and correction

A standalone public-API caller publishes an actual source, starts a derived operation, creates
a 4,096-byte backing, shares it, and drops the original handle. Before the correction its
operation output dimension changes from **4,176 to 0 bytes**, while physical live storage stays
at **8,480 bytes**. A second allocation succeeds under the same **4,176-byte** output limit,
raising physical storage to **12,656 bytes** while both actual backings remain alive. These
numbers describe the baseline executable; they are not elapsed times or the corrected header
layout.

Move the existing single attribution into the allocation's final-owner inner before exposing
the shared handle. Classify the original reservation before transferring it. Every alias now
keeps the same attribution alive. The existing fallible shared allocation and final-owner
release mechanism frees the shared header, destroys its payload, releases the physical lease,
then refunds operation attribution. No lock, allocation registry, extra attribution, or ledger
is introduced. Inline storage uses the same ordered inner without adding a shared header.
Shared header admission continues to use its actual changed layout.

The shared handle no longer exposes the unused post-construction
`prepare_retained_output` method. Real shared output construction classifies the reservation
while it is unique; inline evidence retains its necessary classification method.

## Verification

The new real-operation regression first fails on the baseline because a live alias refunds its
original **215 bytes**. It checks both outcomes after correction: a second allocation is denied
while the alias survives, and releasing the final alias permits the same capacity to be reused.
It also preserves the original Ledger terminal failure after denial and successful completion
after legal reuse. The final fixture uses a 128-byte backing so the capacity envelope and
actual backing agree; an earlier 127-byte fixture correctly admitted a 128-byte envelope and
therefore had an incorrect exact denial assertion. The implementation was not weakened for it.

All **259 Operation tests** pass, including existing concurrent final-owner, cross-thread,
unwind, fallible shared-header, weak-ledger, original-cause and output-completion cases. Strict
Operation Clippy, workspace formatting and whitespace checks pass. No latency improvement or
whole-workspace qualification is claimed for this focused correction. Raw reproduction,
the initial fixture compilation error, behavioral red run and subsequent validation receipts
remain under `target/review/format-depth-execution/active-alias-*` and
`resource-contract-repros-receipt.json`.

## Separate resource-policy findings

Two other public-API reproductions establish a product-contract problem, not this alias defect:

- One `ImportPlan`/clone family admits 1,024 retained Scenes and refuses attempts 1,025 and
  1,026 with `physical-storage-account-unavailable`; dropping one Scene restores admission.
- With a 32,768-byte import limit, the real import peaks at 18,567 bytes. Repeated legal
  replacement edits keep Scene size fixed and independently declare ample edit budgets.
  After retaining 229 reports, the next edit requests 32,801 physical bytes and fails against
  the inherited import account. Releasing the reports lets that same edit recover, with a
  1,736-byte operation peak and 39 actions. Initial 8,192- and 16,384-byte trials fail during
  import and are retained as such in the receipt.

These observations support replacing cross-operation retention quotas with invocation-local
limits. They do not authorize early refunds, cumulative-allocation substitutes, or dropping
real capacity/last-owner checks. The broader contract migration is a separate architectural
unit, with performance effects still to measure.
