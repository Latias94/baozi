---
title: "Retain an opened immutable primary without a staging copy"
type: refactor
date: 2026-11-18
execution: code
parent_plan: docs/plans/2026-11-10-1234-refactor-format-depth-extension-plan.md
baseline: 32600f99373e63c8377e30d73f058c5baa4da46f
---

# Retain an opened immutable primary

An AssetIo memory provider already owns immutable `Arc<[u8]>` payloads. Opening
wraps them in a boxed Cursor, and primary acquisition copies the complete input
into an invocation-owned vector. Expose that real immutable backing through
the ordinary public opened-object interface and retain it through synchronous
import. Both actual memory providers and third-party providers use the same
capability.

Assimp 6.0.6's MemoryIOSystem separates caller-buffer lifetime from the opened
stream shell and retains sidecar IO. It still copies stream reads; this change
does not claim an equivalent Assimp zero-copy interface. Baozi's existing Arc
can retain an immutable primary while existing parser views borrow its slice.

## Implementation

1. OpenedAsset stores either its real reader or immutable shared bytes.
   `from_shared_bytes` derives exact length and preserves identity/hard limits.
   `shared_bytes` exposes only a pristine unread shared object. Stream reading
   remains supported for dependencies and general callers.
2. Both memory providers remove boxed Cursor setup. File/custom reader
   providers keep the existing real reader constructor.
3. BoundPrimary owns either acquired metered bytes or the retained Arc.
   Primary acquisition admits actual logical input and one real retain action,
   reports actual completion, and releases the opened shell through its
   existing cleanup owner. No fabricated read/EOF action or payload reservation.
4. Dependency snapshots, cache identity, self-reference cycle admission and
   final Scene image storage remain with their current owners.

## Accounting and behavior

Every invocation admits the complete actual PrimaryBytes/TotalAssetBytes and
authorized open/work. Shared backing was allocated by the backend/caller;
Import allocates no replacement payload and charges no invented capacity.
Reader storage, parser/graph/diagnostic allocations and final output retain
their real live budgets. This does not meter arbitrary custom backend heap.

Keep request, backend and selected raw caps, original first-cause precedence,
observer/cancellation failures, same-open identity, mutable-memory replacement
stability and destruction before final output. Acquiring shared input reports
one actual byte completion, including zero-length input. A later mutation of
the provider namespace cannot change the opened snapshot.

## Verification and measurement

Use actual MemoryAssetIo, ImmutableMemoryAssetIo and an external shared
provider. Check original payload addresses at detector/parser, logical cap
rejections, no primary staging allocation, release on success/failure and
fresh invocation reuse. Keep reader contracts intact. Test detached primary
image output, nested/repeated sidecars and self-reference cycles.

Run affected IO/Import nextest and strict checks serially, then real format
and public consumers. Reproduce any calibration failure before changing its
expectation; preserve the actual denied operation and cancellation frontier.
Use a separately identified memory-sidecar bundle against the same payloads
through a reader baseline. Report actual time and invocation storage; ordinary
`read_bytes` comparison lanes do not receive this acquisition-copy benefit.
The parent full110/RSS timing criterion remains open and must be requalified
for the final retained integrated source.

## Execution status

The shared primary implementation and bounded static review are complete.
IO/Import passes 525 tests, all four formats and facade pass 1,011 tests,
and strict affected Clippy passes. The existing selected raw-cap regression
also covers shared input below, at and above its cap; all eight tests in that
binary pass. The public bundle executes nested MTL and repeated image
references through both real providers and the reader control, retaining
three physical opens and detached image output.

Two reversed bundle rounds establish the removal of actual primary capacity:
128 bytes for the 97-byte input and 262,144 bytes for the 229,459-byte input.
No ordinary latency gain separates from both IQRs in either round. The
[implementation report](../reviews/2026-11-18-opened-shared-primary.md)
retains absolute values and the reader-control limitation. Current integrated
workspace passes 2,956 tests/six existing skips, 29 doctests and strict checks.
Consumers and fuzz pass; ten actual archives match 613 Rust members and ten
READMEs, with twelve configurations and independent-format/glTF checks passing.
Both original full110 rounds pass every oracle, with 59/57 faster paths,
67/69 within 1.2x and nine over 3x in each. Five original whole-child RSS
ratios pass. This implementation unit is qualified; the original timing goal
remains open, without a principal latency repair claim.
