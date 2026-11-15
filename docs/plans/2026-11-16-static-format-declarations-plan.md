---
title: "Keep static format declarations in their declared storage"
type: refactor
date: 2026-11-16
execution: code
parent_plan: docs/plans/2026-11-10-1234-refactor-format-depth-extension-plan.md
runtime_baseline: 3d9b61396342f479cf3ef4f27d7f3fcd02d14f5e
---

# Keep static format declarations in their declared storage

Actual same-call Pipeline observations locate a registration cost before Import. A second
bounded observation measures the four actual descriptor hooks together at 16.333/16.376 us
for STL1, versus identity admission 1.6465/1.563, schema hooks 0.1675/0.188 and pending-owner
insertion 1.041/0.9995. All 92 diagnostic children plus two plain calls preserve original
outputs and same-child interval sums. These perturbed spans identify an executed responsibility;
they are not an ordinary saving bound or an explanation of the separate Import residual.

The four first-party declarations repeatedly construct fixed strings, normalized lists and
capability/dependency trees. Assimp 6.0.6 instead exposes immutable `aiImporterDesc` constants
from these loaders. Support declared static storage directly while retaining owned dynamic
descriptors for actual extension needs. This is a common declaration/API change, not an STL
parser optimization, a cached global registry or a different validation mode.

## Concrete boundary

Keep `Format::descriptor() -> FormatDescriptor`, the existing dynamic descriptor builder,
registry callback containment, typed options/default compilation, registry/snapshot reuse,
poisoning and request layering. Add a public immutable `StaticFormatDescriptor` declaration
with static strings/slices and existing typed identity/text-profile/role values. One const
`FormatDescriptor::from_static(&'static StaticFormatDescriptor)` validates the declaration
and retains its original storage; it must be usable in a constant expression on Rust 1.95.
Dynamic construction retains its owning storage. Existing readers, exact iterator lengths,
stable sorted order, semantic equality and lifetime-independent registry ownership remain.

Static lists are authored in canonical sorted order and checked for grammar, bounds,
duplicates and required fields at construction. Reuse the same pure byte/field predicates
between static and dynamic construction. Dynamic validation retains detailed owned errors.
Const construction may reject invalid literal declarations by a clear const panic; it is not
an unchecked constructor or an already-validated flag. Do not introduce a public validator
trait, proof token, generated registration scheme or per-format shortcut.

Keep the declaration representation compact: one private static/owned storage distinction,
not an additional allocated owner around every dynamic descriptor or a field-by-field generic
framework. Common readers must project facts directly from their actual storage. Runtime-owned
metadata remains supported without leaking strings. Capability/source/role values are unchanged.

Make the existing fixed-array FormatId and dependency-role construction available to constants
using their original grammars, with no representation or allocation change. Add only the narrow
const text-profile construction needed by the real four declarations, sharing set/field checks
with the dynamic builder. Do not create new format identities or relax text caps/recovery rules.
Move each first-party descriptor to one checked constant and remove its replaced runtime metadata
builder path. No LazyLock, prewarming, extra builtin registry or alternate parser is introduced.

## Verification and retention

Use existing descriptor grammar, duplicate, profile, registry, support-matrix and independent
extension tests. Add bounded evidence for static/dynamic reader equality and invalid static
claims, plus the real constant declarations as compile-time checks. Preserve actual callbacks,
source precision, budget/error ownership, cancellation and Scene publication unchanged.

Only the main thread runs Cargo/fmt/build/measurement, serially in the shared target. Review
typed claims and storage projections, run related checks and ordinary two-round comparisons
against the exact qualified resource-facts runtime, including Extract. If ordinary results do
not improve, report that fact and judge API/storage value explicitly; do not relabel the locating
spans as gains or silently accept a regression. Perform the existing full consumer/package/
110-path/RSS qualification for retained production source. The parent goal remains active.

## Execution result

Implemented and qualified. First-party declarations retain checked static storage, independent
formats can use the same API, and dynamic owned construction remains. Existing registry reuse,
callbacks/poisoning, options, claims, text policies and source/Scene obligations are unchanged.
The bounded source review has no confirmed findings. All-target Rust 1.95 compilation, 2,901
workspace passes/six skips, 29 doctests, strict checks, consumers and ten actual archives pass.

The [result report](../reviews/2026-11-16-static-format-declarations.md) retains the complete
ordinary and diagnostic evidence. Two reversed 32-memory-path comparisons have one repeated
gain (GLB32 Extract) and no new repeated regression. Small OBJ Prepare and STL1 Pipeline have
lower paired medians but differences remain within dispersion. The final original 110-path
rounds retain four paths above 3x and 43/44 above 1.2x; all five original RSS cases pass 3x.
The declaration interface repair is retained without claiming the remaining Import execution
cause is solved. Continue investigating actual current Import cost, preserving the earlier
large OBJ extraction uncertainty and the original active parent goal.
