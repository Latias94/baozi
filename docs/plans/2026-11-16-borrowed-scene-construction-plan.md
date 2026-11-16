---
title: Borrow one pending Scene across common construction stages
date: 2026-11-16
status: complete
result: rejected
---

# Borrow one pending Scene across common construction stages

The current source-independent head returns a populated `SceneHead` by value.
The geometry bridge consumes its map and returns a second aggregate, then the
tail returns all completed tables through the Import forward. These handoffs
serve internal sequencing. Actual fields and the node compiler must survive;
the intermediate owned aggregates are not product obligations.

Keep one private construction inside the existing pending-output callback.
The two concrete Import forwards borrow that construction and return unit.
Keep geometry's original source error type, domain order, capacity/work
admission, semantic detail, compiler scratch lifetime, real Validate boundary,
central destination relations and consuming publication. No per-domain readiness
flags, placeholder allocations, new executor or additional reservation.

Assimp's `BaseImporter::ReadFile` owns one fresh `aiScene` while its selected
loader fills fields. Baozi additionally keeps its existing failure, budget and
publication contracts. This is a common construction change, not an STL shortcut.

The current native STL entry has 103,219 user instructions and 44 code-page
faults; its common head/tail include 15,349/16,809 instructions with descendants.
These overlap and are not removable costs. Static ARM64 output confirms large
aggregate return destinations and stack traffic; it does not price ordinary
handoffs. No principal latency gain is assumed.

1. Replace owned phase aggregates with one opaque pending construction; migrate
   the concrete forwards and remove their old exports.
2. Check supported failure/control/lifetime behavior and ordinary linked output.
3. With all agents and toolchain jobs ended, run the existing two reversed
   32-memory-path comparisons against `cf5c0ab3`, retaining all original oracles.
4. Report absolute medians/IQRs and all regressions. The private empty-field
   initializer adds maintenance, so an interface change alone is insufficient:
   retain only with at least one affected Import/Pipeline reduction of 1 us or
   more, exceeding both IQRs in each round, and no repeated increase meeting the
   same screen. Otherwise withdraw precisely this experiment. This descriptive
   screen is not a confidence interval. Do not add layout or inlining controls
   to rescue it.

The parent U1–U9 scope and original full 110-path/RSS obligation stay active.
Current full qualification belongs to `cf5c0ab3`, not this unmeasured candidate.


## Executed result

The five-file candidate passes Core/Import 1,193 tests/four existing skips,
all-target/all-feature check and strict Clippy, formatting and ordinary release.
Both reversed 32-path ordinary pairs pass all original oracles. There are zero
qualifying gains and one qualifying GLB32 Extract regression; `__text` grows
3,844 bytes. The predeclared gate fails. The exact owned patch is withdrawn and
all 603 runtime / 936 qualification inputs match accepted `cf5c0ab3` again.
See the [result and full paired export](../reviews/2026-11-16-borrowed-scene-construction.md).
No runtime candidate remains. This experiment is complete; the parent goal is not.
