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

The admitted terminal snapshot moves with its physical owner. Postprocess projects its scalar facts
and releases that backing immediately; retained tables and edit buffers stay charged until their
last real owner releases storage. Physical release destroys storage before refunding its charge,
and uncertain cleanup retains charge and account poison. These source contracts do not establish
integrated build acceptance or a performance result.

See the [API tiers](https://github.com/Latias94/baozi/blob/main/docs/adr/0006-public-api-versioning-and-crate-stability-policy.md),
[operation accounting contract](https://github.com/Latias94/baozi/blob/main/docs/adr/0047-operation-ledger-evidence-and-resource-accounting.md),
[format support matrix](https://github.com/Latias94/baozi/blob/main/docs/formats/support-matrix.md), and
[repository](https://github.com/Latias94/baozi).

Licensed under [MIT](https://github.com/Latias94/baozi/blob/main/crates/baozi-operation/LICENSE-MIT) or [Apache-2.0](https://github.com/Latias94/baozi/blob/main/crates/baozi-operation/LICENSE-APACHE), at your option.
