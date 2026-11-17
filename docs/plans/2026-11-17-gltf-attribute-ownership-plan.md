---
title: Model glTF fixed attributes directly
type: refactor
date: 2026-11-17
parent: docs/plans/2026-11-10-1234-refactor-format-depth-extension-plan.md
baseline: 1c7f7f93
status: complete
---

# Fixed semantics and one variable owner

The current persistent GLB32 diagnostic attributes about 34.5 microseconds to
declaration admission and validation. Source inspection finds a separately
owned general semantic directory in every primitive, although consumers
primarily need fixed POSITION/NORMAL/TANGENT access, numeric set traversal
and exact custom names. Assimp's named semantic families support this model;
its independent per-family vectors and permissive name parsing are not copied.

Represent P/N/T as optional accessor slots in the primitive. Store indexed
and custom declarations in one document-owned metered table and retain
host-sized ranges. Sort only each variable range with the existing fallible
sort. Preserve the previous complete semantic traversal order where it
determines competing failures, and the current emitted P/N/T, UV, color,
custom order. Do not reserve by an untrusted set suffix or impose a set ceiling.

Delete the attribute-specific semantic duplicate pass. The existing JSON
reader rejects equal decoded keys, indexed names require canonical decimal
spelling, and custom names retain exact bytes. Accepted semantic decoding is
injective; a second equality pass owns no remaining protection. Keep JSON
duplicate diagnostics and source ranges, including escaped keys and GLB offsets.
Move the old pair-loop cancellation probe to actual variable-tail sorting.

Migrate actual consumers directly: document wrappers and global validation,
selected geometry/reference closure, influence pairing, morph base checks
and vertex-view validation. Keep global versus selected obligations, exact
stream/cell limits before dependency I/O, true allocation admission, bounded
control checks, numeric interpretation and accessor origins. Do not add
another map facade, alias, compatibility branch, interner or duplicate checker.
All Baozi-owned contracts remain v1.

Verify the current format suite, focused duplicate/order/owner cases, strict
format checks and public asset/fuzz consumers. Only add missing behavior
coverage; reuse existing ninth-set, seventeen-influence-set, custom-field,
selection, exact-budget and source-lifetime regressions.

Measure against the saved flat-normalized-geometry complete caller with the
same inputs, build path, profile, first/subsequent treatment and original
semantic/precision oracle. Record absolute values and actual work. Gains are
unknown; retain the representation only with preserved behavior and a concrete
ownership simplification. A diagnostic result cannot replace the original
110-path/RSS/package qualification. Only the parent runs Cargo or collects;
all agents must be closed before collection. No new dependency or public
authoring interface is required.

The fixed slots, shared variable tail and all consumers are migrated. The old
semantic pair scan and its artificial cancellation hook are removed. All 541
format tests, strict format checks, 145 asset tests/one skip, 16 fuzz tests,
fuzz binaries and formatting pass. The scoped correctness review has zero
confirmed findings and its twelve source hashes match the measured input.
Two reversed complete-call comparisons pass 24,656 calls and 368 analytical/
precision checks. GLB32 subsequent calls improve from 80.771/81.917 to
78.958/78.667 microseconds; first-call improvement is not established.
The [report](../reviews/2026-11-17-gltf-semantic-attributes.md) retains the
absolute values and qualification limits. The parent goal remains active.
