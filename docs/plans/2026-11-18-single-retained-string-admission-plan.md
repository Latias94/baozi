---
title: "Admit retained strings through their actual writer"
type: refactor
date: 2026-11-18
baseline: 809071d1c3e20e51e5e7101785d7099adc087be8
---

# Admit retained strings through their actual writer

The same Import `CanonicalStringBytes` dimension is charged by format-side
predictions or temporary-string handling and by Core's actual retained writers.
Core already receives this dimension through `StoreExecutionPolicy` and admits
semantic bytes before each final storage allocation. The parser contributions
therefore consume final-output quota again, including values never retained.

A real glTF regression demonstrates one consequence: four material bindings to
one 4,096-byte texture name reject an 8,192-byte cap. Removing per-binding copies
from the format preflight exposes a second actual Ledger rejection, 8,836 bytes,
when a provisional format charge and the final metadata writer both admit that
same name. Keep both failed receipts. Do not widen the cap to hide double charging.

## Final ownership

Core's existing actual output writers remain the sole cumulative owner of the
retained-string quota. Keep `ImportDimension::CanonicalStringBytes`, its configured
limit, semantic-byte admission before allocation and typed original Ledger cause.
No second ledger, string catalogue, replay proof, unbounded allocation or quota
bypass is added.

Remove parser work classes that debit that final-output dimension. Migrate real
source text copying to the existing WorkUnits counter and retain explicit whole
source-string bounds. Delete a charge-only replay when no actual copy/scan occurs.
Actual temporary buffers remain covered by their original physical ScratchBytes
and invocation-wide capacity limits.

Formats retain meaningful source preflight before dependency I/O, including
per-value string bounds, source/metadata shape and any already established
selected-string lower bound. Such preflight may reject impossible output without
debiting the cumulative final writer's quota. Final writer admission remains
necessary even when an early bound passes.

glTF preflights image names/URIs and texture names at their actual selected owner.
Preflight each external image URI once per image; acquisition owns the actual
resolved identity. Remove the old resolved-path string directory when it has no
remaining payload consumer. Material bindings retain their own
source key and texture reference; they do not create another image URI or texture
display name. Remove obsolete binding-time document/image/resource lookups after
the actual selected texture map has been built and qualified.

## Scope and verification

Migrate Import, STL, OBJ/MTL, PLY, glTF, the independent format and every real
consumer of removed work classes together. Keep no unpublished compatibility
variant. Source-specific policy remains in its format; the final quota owner is
one shared execution rule.

Use actual public imports to prove one retained name succeeds at its true quota
and one byte below is rejected, including source strings copied or referenced
more than once. Keep malformed references, predependency denials, source
precision, cancellation, typed first cause, independent owner lifetime and
failed-edit atomicity. Migrate old exact assertions only when they count work or
quota that actually disappears.

Run focused regressions first, then affected and workspace nextest/doctests,
strict lint/fmt, public consumers, independent format and actual package checks.
Freeze the integrated source and qualify an ordinary binary against the original
two full 110-path rounds and five RSS cases. Report absolute observations and any
paired attribution separately. No speedup follows merely from fewer quota debits.

This plan implements parent R7/R8/R10/R11 without reducing the original U1–U9
scope or completing its still-open first-use timing target. No push, PR, package
publication, format expansion or new dependency is part of this change.

## Result

The single quota owner is implemented across all four formats. Public tests
verify the shared texture name at its original cap and exact 304/303-byte
acceptance and denial. Workspace 2,938/6 skips, 29 doctests, strict Clippy,
formatting, independent consumers and actual archives pass. The full comparison
qualifies the current binary and finds three remaining timing breaches.
All five RSS cases pass. See the [implementation report](../reviews/2026-11-18-single-retained-string-admission.md).
