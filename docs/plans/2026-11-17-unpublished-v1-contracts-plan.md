---
title: Keep unpublished Baozi contracts at v1
type: refactor
date: 2026-11-17
parent: docs/plans/2026-11-10-1234-refactor-format-depth-extension-plan.md
baseline: 1e94bbb1829de5e6285442230086fb2d63031f4c
status: complete
---

# One current draft contract

Baozi has not been released. Internal implementation iterations are not released
protocol versions. Keep each Baozi-owned contract at v1, migrate its current
producers and consumers directly, and remove historical compatibility paths
where they exist. This includes preparation work, kernel/manual diagnostics,
the scale probe, canonical Scene snapshots and native-filesystem baseline
schemas. Keep the separate contracts distinct: kernel-only actions are not
whole-operation preparation actions.

Do not change glTF/GLB standards, Assimp or Rust versions, dependency package
identities, Cargo lockfile formats, third-party extension schemas or user-owned
format-option/source-identity versions. Snapshot field tags are field identities,
not schema versions. Resource-graph mutation revisions are live change counters,
not protocol versions. Neither is reset.

Keep historical measurement reports and their original binary/source identities.
Update current authoritative documentation to describe the current contract
without accumulating superseded internal revision narratives. Keep a single
current reader/encoder for each actual protocol; do not add a migration registry,
old-version alias, decoder switch or new validation framework.

The selected-edit profile membership deletion is integrated at the same time.
Its receiving writer retains the real entity/source checks, while the duplicate
post-write traversal, private module and traversal-only tests are removed under
the [receiving-profile plan](2026-11-17-receiving-profile-membership-plan.md).
This shared responsibility change is independent of resetting version labels.
Fresh Import's real Validate/DraftBuilt boundary and operation precedence remain.

Verify the existing six handwritten snapshot vectors by hashing their complete
old transcripts independently, then change only the little-endian revision
field and derive the new literal digests. Run current workspace and consumer
regressions, strict checks, actual packaged consumers and the same performance
oracles on the final v1 source. Preserve the completed pre-v1 candidate data
under its original identity; never relabel it as a v1 measurement. No performance
gain is predicted from version labels or from the neutral profile deletion.

Only the parent runs Cargo and collects measurements. Close the two bounded
code/document workers before collection. Reuse the root target and unchanged
Rust 1.95.0 build recipe. Commit the finished owned scope precisely without
pushing, opening a PR or publishing a package. The parent performance goal stays
active until its actual current-source requirements are met.

The sole current producers and consumers are migrated, both workers are
complete and closed, and the six independent snapshot vectors pass. All eleven
current-source workspace/strict/doc/consumer/fuzz/format checks pass against 944
frozen inputs. Normal `4f9b9381` is built from 1,012 exact inputs and the original
isolation is restored. Both reversed original32 comparisons retain zero
qualifying gains/regressions. Both full110 rounds pass every oracle; timing
still has 3/4 paths above 3x with three repeating. Five same-method RSS cases
pass 3x. The [report](../reviews/2026-11-17-unpublished-v1-contracts.md) preserves
all absolute values. Accepted `9ab19e50` passes actual archive consumers:
ten archives match all 442 Rust members, twelve feature configurations execute,
the independent format passes eight tests and glTF passes eight/one skip.
All 1,068 distinct ordinary/verification inputs match accepted Git bytes.
This bounded v1 cleanup is complete. No old-version decoder, alias or migration
path is introduced; historical measurement data retains its actual identity.
The parent timing goal remains active and unmet.
