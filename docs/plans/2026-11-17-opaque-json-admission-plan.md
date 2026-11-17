---
title: Keep JSON key authority at interpreted objects
type: refactor
date: 2026-11-17
parent: docs/plans/2026-11-10-1234-refactor-format-depth-extension-plan.md
baseline: b5ab4949
status: complete
---

# Interpret members without interpreting opaque descendants

The reader currently collects, decodes, compares and sometimes sorts every
object's names, including descendants whose only consumer retains their raw
JSON bytes or ignores them. Source inspection found no consumer requiring
unique names inside those opaque values. This is an unpublished policy
restriction, not a JSON grammar requirement.

Make the existing direct-member duplicate checker opt in when
`Decoder::object` begins interpreting an object. Newly opened grammar frames
start without key collection. Marked frames retain the existing decoded-name
identity, exact later-key error range, failure ownership, budget and control
behavior. Unmarked descendants retain complete grammar, strict UTF-8,
token/record/depth limits, actual input work and bounded byte-window polling.
Do not build duplicate scratch or classify semantic member names that no
interpreter consumes.

Keep an interpreted parent's keys across opaque children. A marked object
drained after a deferred semantic issue retains its own close-time check.
Do not turn checking off globally in `drain`, and do not introduce a second
duplicate implementation, schema-name registry, mode framework or new parser.

Interpreted duplicates continue to fail. Simply allowing field assignments to
overwrite would leave older payloads, source ordinals and shared attribute
entries attached to the wrong declaration. Full last-wins is not selected.
Opaque extras instead retain their exact original JSON bytes, including
repeated names, without choosing a semantic winner.

Migrate policy-specific tests and current ADR/format documentation. Keep
typed and outer-member duplicate errors across glTF/GLB, escaped names,
supplementary scalars, opaque nesting and deferred interpretation. Verify
that raw extras survive unchanged and malformed opaque syntax, UTF-8,
resource exhaustion and cancellation still fail.

Run format nextest/strict checks and public asset/fuzz consumers serially.
Measure complete imports with actual opaque payloads before claiming savings;
the original GLB32 case contains no such wide payload and no gain is forecast
for it or for the tiny OBJ/STL first-use paths. All current Baozi contracts
remain v1. The original complete timing/RSS/package authority remains
`b5ab4949` until separately refreshed.

The [implementation and measurement report](../reviews/2026-11-17-opaque-json-admission.md)
records the completed scope. Final format tests pass 542/542, strict format
checks pass, assets pass 145/one skip, and fuzz passes 16 plus binary checks.
The bounded independent source review finds no confirmed defect. Two reversed
complete-import diagnostic rounds pass 276 children and all 552 boundary checks.
The original GLB32 control has no stable change; adding 256 unique opaque extras
or vendor members shows a stable 289–292 microsecond subsequent-call reduction.
No original CLI speedup, RSS result or completion of the parent goal is claimed.
