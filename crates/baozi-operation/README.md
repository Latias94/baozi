# baozi-operation

Runtime-neutral operation control and accounting used by Baozi's core, import, and
postprocess layers. This crate provides cancellation and progress mechanisms,
resource ledgers, capacity planning, and retained-storage accounting and evidence.

This is an internal/backend support layer. Cross-crate visibility does not give
its mechanisms a stable direct-consumer contract. Applications should start with
the public [baozi facade](https://github.com/Latias94/baozi/blob/main/crates/baozi/README.md);
canonical construction and consuming completion remain internal integration surfaces.

Import and postprocess use one `DirectStoreOperation` per canonical invocation, with its original
coordinator, ledger, control and physical account. Derived edits acquire the exact source account
by cloning its original owner and binding exact source lineage. Source-bound construction stages
private tables; consuming completion settles work/cleanup, closes final control, reserves a generation
only for changed output, and completes the original numerical ledger. No-output completion performs the
same terminal checks without creating a generation or lineage. There is no bind/attach assembly,
fallback publication, encoded record directory or detached proof product.

Each owning layer supplies its ordered, dense dimension policies to the original operation.
Hidden numerical calls use `usize` positions; actual rows retain their domain labels for truthful
runtime errors. Execution policies contain positions, and the single active producer frame owns
their pending positions and completion debt. Ledger identity, source-bound output origins and
physical-account ownership prevent resources or candidates from being exchanged between invocations.

Cloning an immutable retained owner creates no two-role numerical sharing plan or post-clone
completion transaction. Actual domain work/count admissions and bounded control govern loops;
original account/source checks, real capacity/lease admission and last-owner release govern storage.

Retained integration supports concrete Baozi storage fields. Inline and shared payloads use ordinary
Rust destruction before checked physical and logical release; arbitrary owning plugin payloads have
no destructor quarantine contract. Control, reader and evidence-producer extensions keep their own
disposal boundaries. Closed builders keep partial storage local through cleanup and unused-admission
rollback. Arbitrary escaped builder allocations have no containment contract.

The admitted terminal snapshot moves with its physical owner. Postprocess projects its scalar facts
and releases that backing immediately; retained tables and edit buffers stay charged until their
last real owner releases storage. Physical release destroys backing and its final header before
refunding the charge, then ends operation attribution. Source contracts do not establish integrated
build acceptance or a performance result.

The physical account has one shared counter mutex and actual byte/allocation limits. Snapshots
contain only current, peak and cumulative admitted resource counters. Expected capacity/checked-add
failures remain typed. Private callback-free counter contradictions use standard Rust mutex/invariant
semantics. There are no account action permits, health latches, containment event domains or account
locks over numerical completion. `StoreCompletionError<D>` carries publication-ID exhaustion or the
original local Ledger cause with its source chain; sibling physical owners retain their real leases.
See [physical ownership](https://github.com/Latias94/baozi/blob/main/docs/adr/0044-retained-physical-storage-ownership-and-account-lineage.md).

`LedgerSnapshot` contains scalar observations and one dense dimension backing moved from the
original admitted terminal staging. Import exposes its typed dimension observations; Postprocess
copies its ten resource scalars and releases that backing. Numerical phase byte accounting, reusable
work layouts, general checkpoints, interim full snapshots, generic finish and reservation relabel/split
protocols are removed. Observer progress phases and Import's session-owned `last_completed()`
boundaries, including `DraftBuilt` and `Validated`, remain independent of numerical accounting.
Progress reporting without an observer is only a cancellation/deadline checkpoint; it retains
no presentation history and does not reject unseen progress values. An installed observer keeps
bounded state, monotonicity checks, coalescing and final cancellation delivery.

See the [API tiers](https://github.com/Latias94/baozi/blob/main/docs/adr/0006-public-api-versioning-and-crate-stability-policy.md),
[operation accounting contract](https://github.com/Latias94/baozi/blob/main/docs/adr/0047-operation-ledger-evidence-and-resource-accounting.md),
[format support matrix](https://github.com/Latias94/baozi/blob/main/docs/formats/support-matrix.md), and
[repository](https://github.com/Latias94/baozi).

Licensed under [MIT](https://github.com/Latias94/baozi/blob/main/crates/baozi-operation/LICENSE-MIT) or [Apache-2.0](https://github.com/Latias94/baozi/blob/main/crates/baozi-operation/LICENSE-APACHE), at your option.
