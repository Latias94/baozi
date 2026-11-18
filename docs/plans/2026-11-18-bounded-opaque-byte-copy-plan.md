---
title: "Copy opaque retained byte payloads through bounded bulk actions"
type: perf
date: 2026-11-18
execution: code
parent_plan: docs/plans/2026-11-10-1234-refactor-format-depth-extension-plan.md
baseline: 3b25eb2c
assimp_reference: a79ff6bbce54d3e01186a918dc6374ed55317426
---

# Copy opaque payload bytes at their actual work boundary

A real OBJ/MTL/encoded-image bundle with a 64-MiB dependency reports
67,113,966 completed work units. Native sampling places 148 of 149 main-thread
samples in final appearance retention, largely in per-byte action admission
and completion. The checked writer calls generic `append`, which performs
one observed `push` action for every image byte. Existing final text copying
already uses bounded byte spans. Neither encoded images nor opaque metadata
bytes require scalar interpretation at each byte.

Use the existing bounded byte-action mechanism for these actual opaque
payload copies. Preserve byte-based work admission and completion, real
capacity, exact output, bounded polling and partial-output cleanup. The
intended removal is repeated per-byte action administration, not logical
input/output accounting or a final Scene copy. Assimp 6.0.6's embedded image
import transfers `Image::StealData()` to `aiTexture::pcData`; it supplies no
precedent for independent semantic callbacks on each encoded byte.

## Implementation and scope

1. Generalize the existing final-text byte-copy helper to return its real
   `TableRange<u8>`. Text callers wrap that range where needed. Keep the
   existing bounded quantum and byte-weighted action/control implementation.
2. Route final encoded-image bytes, opaque metadata bytes and their actual
   metadata-compaction copy through the same helper. Do not alter numerical
   scalar validation, row writes, source acquisition or cache ownership.
3. Add a focused regression that distinguishes byte admission from one
   operation per byte, preserves exact payloads/work and checks refusal
   before the next chunk. Retain the existing real cancellation/signal-unwind,
   allocation, text-budget and metadata-compaction tests.

The selected runtime change is complete opaque-copy behavior in Core.
Dependency snapshot sharing is a separate investigated ownership opportunity,
not part of this treatment. There is no new executor, provider mode, public
option, compatibility path or dependency.

## Measurement and decision

Use the separately identified real public bundle with nested MTL, one encoded
image reused by two bindings, three physical opens and detached final output.
Compare exact before/after release binaries on 64-byte and 4-MiB images, with
twenty fresh retained children after three excluded children and reversed
binary order in two rounds. Keep work, live peaks and complete exact-image
checks. No build, test, agent or competing sampler runs during collection.

The opportunity is the located byte-loop administration, not an estimated
number of removable microseconds. Require a same-direction improvement beyond
both endpoint IQRs in both rounds for the large-image case, with no explained-
away small-case regression. Preserve original comparison callers/fields;
this bundle is not one of the original 110 lanes and does not solve the
small-model first-use gap by definition. Run the existing affected behavior,
strict and public-consumer checks before retaining the change. Final broader
qualification belongs to the eventual integrated source.

## Execution status

The implementation passes the original refusal, real cancellation/unwind,
allocation and exact-output contracts. Core/Postprocess passes 1,114 tests
with six existing skips. Integrated workspace verification passes 2,957 tests
with six existing skips, all doctests and strict all-target/all-feature Clippy.
Assets passes 145 tests with one existing skip, Scene passes ten, and fuzz
passes sixteen library tests plus all binary checks. Workspace fmt/diff and
the ordinary release build pass. All 1,069 frozen verification inputs match;
the ordinary executable has 602 frozen inputs.

The matched public resource-bundle comparison is complete: all 368 fresh
children pass, with the same byte-based work and retained peaks. A 4-MiB
encoded image changes from 22.2–22.8 ms to 0.68–0.73 ms in the two reversed
rounds. Both gains exceed both endpoint IQRs. Small 64-byte nominal increases
do not separate from the IQRs; they remain explicit, without an equivalence
claim. The [result and absolute values](../reviews/2026-11-18-bounded-opaque-byte-copy.md)
distinguish this bundle from the original Assimp comparison.

The next complete archive, original110 and five-RSS campaign will qualify the
integrated Node/resource-observation follow-ups rather than repeat the whole
campaign after each local unit. This change has no new original110, whole-process
RSS or archive qualification. The last complete source remains `5fbdb5d1`;
the parent goal remains active.
