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
through admitted share work. Source-bound typed construction stages private owners; consuming
completion settles work and cleanup, closes final control, reserves a generation only for changed
output, and checks account eligibility during numerical commit. No-output completion performs the
same terminal checks without creating a generation or lineage. There is no bind/attach assembly,
fallback publication, encoded record directory or detached proof product.

Each owning layer supplies its fixed accounting phases and dimensions to the same generic
operation. Runtime/work/ledger errors preserve the original dimension type. There is no dynamic
Store catalog, key-domain authority, label-resolution directory or implicit generic key default.
Ledger identity, invariant execution layouts, source-bound output origins and physical-account
ownership still prevent resources or candidates from being exchanged between invocations.

The admitted terminal snapshot moves with its physical owner. Postprocess projects its scalar facts
and releases that backing immediately; retained tables and edit buffers stay charged until their
last real owner releases storage. Physical release destroys storage before refunding its charge,
and uncertain cleanup retains charge and account poison. These source contracts do not establish
integrated build acceptance or a performance result.

Account quarantine exposes mandatory actual first evidence through
`AccountPoisoned::first_poison_evidence(self) -> AccountPoisonEvidence`, preserving its original
reason and `u128` ordinal. The error has no snapshot getter or rejection-time statistics; Display
reports first evidence without a cumulative count. Full explicit account snapshots remain a
separate observation and cannot recover the removed rejection-time facts. Retained-charge
disposition, the independent finalization reason and original source chains remain intact under
[the physical ownership contract](https://github.com/Latias94/baozi/blob/main/docs/adr/0044-retained-physical-storage-ownership-and-account-lineage.md).

`LedgerSnapshot` and `ImportLedgerSnapshot` have no `last_completed_phase()` getter; the removed
numerical field always contained `None`. Actual phase current/peak byte attribution and Import's
session-owned `last_completed()` boundaries, including `DraftBuilt` and `Validated`, remain.

See the [API tiers](https://github.com/Latias94/baozi/blob/main/docs/adr/0006-public-api-versioning-and-crate-stability-policy.md),
[operation accounting contract](https://github.com/Latias94/baozi/blob/main/docs/adr/0047-operation-ledger-evidence-and-resource-accounting.md),
[format support matrix](https://github.com/Latias94/baozi/blob/main/docs/formats/support-matrix.md), and
[repository](https://github.com/Latias94/baozi).

Licensed under [MIT](https://github.com/Latias94/baozi/blob/main/crates/baozi-operation/LICENSE-MIT) or [Apache-2.0](https://github.com/Latias94/baozi/blob/main/crates/baozi-operation/LICENSE-APACHE), at your option.
