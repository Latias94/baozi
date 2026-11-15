# baozi-operation

Runtime-neutral operation control and accounting used by Baozi's core, import, and
postprocess layers. This crate provides cancellation and progress mechanisms,
resource ledgers, capacity planning, and retained-storage accounting and evidence.

This is an internal/backend support layer. Cross-crate visibility does not give
its mechanisms a stable direct-consumer contract. Applications should start with
the public [baozi facade](https://github.com/Latias94/baozi/blob/main/crates/baozi/README.md);
canonical construction and consuming completion remain internal integration surfaces.

`DirectStoreOperation::try_new(control, limits, policy)` creates one independently limited
invocation with its original coordinator, ledger and control. Core's edit transaction owns the
actual source borrow and that operation together; build and completion cannot pair a second
source with a raw operation. Private tables and candidate origins stay sealed. Consuming completion
settles work and cleanup, closes final control, reserves one Core generation only for accepted
changed output, and completes the original ledger. No-output completion performs the same terminal
checks without a generation. Successful output is `(payload, generation)`, without a lineage receipt.

Each owning layer supplies its ordered, dense dimension policies to the original operation.
Hidden numerical calls use `usize` positions; actual rows retain their domain labels for truthful
runtime errors. Execution policies contain positions. Root callbacks borrow a scalar
`ObservedWork<'_>` loan, `Copy` callbacks keep a local host guard, event execution keeps local
Idle/Begun state and its captured control cost, and a prepared storage factory owns its admitted row
and forecast. No observed-work state escapes those hosts. `work_counters(position)` returns only
`(attempted, consumed)`. Reservations and private candidate origins retain the original
`LedgerIdentity`; equal dimension labels or source generations cannot authorize a foreign invocation.

Actual work/count admissions and bounded control govern loops. `CapacityPlan` envelopes admit
actual headers and backing before allocation and qualify returned capacities. Reservations take
bytes; binding a valid inline payload is infallible, while shared header allocation remains
fallible. Sharing checkpoints and clones the real immutable allocation, with no numerical clone
plan or post-clone completion transaction.
Zero-byte growable scratch reservations retain their original identity and must end before completion.

Retained integration supports concrete Baozi storage fields. One attribution follows each shared
allocation through its last actual alias. Dropping an earlier handle refunds no active invocation
bytes. Final shared release frees the header, destroys payload/backing, then releases attribution;
inline owners destroy payload first. Arbitrary owning plugin payloads have
no destructor quarantine contract. Control, reader and evidence-producer extensions keep their own
disposal boundaries. Closed builders keep partial storage local through cleanup and unused-admission
rollback. Arbitrary escaped builder allocations have no containment contract.

Retained-output classification replaces the strong ledger edge with a `Weak` edge without refunding
active live bytes. Completion checks work-row shape and physical storage residue, then destroys
the original ledger before exposing returned owners. Published Scenes and reports retain no strong
ledger or control edge; later drops free storage without revising completed evidence.

Persistent accounts, factories, plan-family slot caps, physical byte/allocation quotas, leases and
publication-lineage IDs are removed. Each import or edit keeps its actual invocation work, live-byte
and private evidence-storage limits. Completed results may together exceed any one invocation's
budget: Baozi no longer governs aggregate retained memory across operations. No dummy account,
optional fast mode, replacement proof token or registry supplies that policy. Expected capacity,
allocation and ledger failures remain typed; `StoreCompletionError<D>` retains the original typed
`Ledger(LedgerCause<D>)` detail. See [storage ownership](https://github.com/Latias94/baozi/blob/main/docs/adr/0044-retained-physical-storage-ownership-and-account-lineage.md).

`DirectStoreFinished<T, G>` carries `StoreResourceUsage`: the invocation peak, scratch peak,
attempted work and completed work from the original numeric roles. Both output and no-output
completion return these same four scalar facts. Import and Postprocess expose those facts without
allocating, projecting or retaining a dimension report backing. The ledger keeps its actual work
and storage rows, administrative admission, row-shape and physical-residue checks.
Terminal sealing and closing are infallible mode transitions; final control reports
`ControlCause` directly, while ledger completion and resource extraction preserve typed
`LedgerCause<D>` details through `StoreCompletionError<D>`.
Numerical phase byte accounting, reusable work layouts, general checkpoints,
generic finish and reservation relabel/split
protocols are removed. Observer progress phases and Import's session-owned `last_completed()`
boundaries, including `DraftBuilt` and `Validated`, remain independent of numerical accounting.
Progress reporting without an observer is only a cancellation/deadline checkpoint; it retains
no presentation history and does not reject unseen progress values. An installed observer keeps
bounded state, monotonicity checks, coalescing and final cancellation delivery.

These source contracts establish neither integrated build acceptance nor a performance result.

See the [API tiers](https://github.com/Latias94/baozi/blob/main/docs/adr/0006-public-api-versioning-and-crate-stability-policy.md),
[operation accounting contract](https://github.com/Latias94/baozi/blob/main/docs/adr/0047-operation-ledger-evidence-and-resource-accounting.md),
[format support matrix](https://github.com/Latias94/baozi/blob/main/docs/formats/support-matrix.md), and
[repository](https://github.com/Latias94/baozi).

Licensed under [MIT](https://github.com/Latias94/baozi/blob/main/crates/baozi-operation/LICENSE-MIT) or [Apache-2.0](https://github.com/Latias94/baozi/blob/main/crates/baozi-operation/LICENSE-APACHE), at your option.
