# Use actual profile owner counts directly

Delete the private `ProfileOwnerLayout` wrapper and its `try_new` function.
The function only returned `Ok(Self { counts })`; it performed no layout
construction or validation. Its callers nevertheless unwrapped, mapped or
discarded that artificial failure. The existing `ProfileOwnerCounts` now
supplies the same owner-membership operation directly. No replacement type,
alias, cached directory or compatibility constructor is introduced.

Fresh construction still checks all actual table lengths when converting to
`u32`. `SceneEvidenceCounts::profile_owner_counts` still returns `Option`:
subtracting the synthetic root from an invalid zero-node count is a real
failure. Owner normalization and relation closure retain every previous
comparison, including authored-node translation, per-domain bounds, and
primitive-local attribute membership. Edits keep the same destination facts
and validate the same rewritten metadata.

The change spans six production files and eight existing test files.
Tests construct the actual counts directly; fixture values, assertions,
budgets, cancellation and cleanup behavior do not change. There are no new
tests for this representation-only deletion. Main-thread validation passes
**743 Core tests with four existing skips**, strict Core all-target/all-feature
Clippy, Import and Postprocess all-target/all-feature checks, and final
workspace formatting/diff checks, using Rust 1.95.0 with locked offline
dependencies. Source hashes remain unchanged throughout those checks.

This is obsolete-protocol cleanup, not a performance experiment. An always-Ok
private wrapper may already disappear during optimization; no instruction,
page or latency reduction is claimed. The last complete timing/RSS/archive
authority remains runtime `971c3f05` in the
[complete qualification](2026-11-17-inline-factory-qualification.md).
Its measurements are not reassigned to the subsequent source cleanup.
The original performance goal remains active and unachieved.
