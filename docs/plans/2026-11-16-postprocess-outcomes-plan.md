---
title: "Report actual postprocess outcomes through one geometry owner"
type: refactor
date: 2026-11-16
execution: code
parent_plan: docs/plans/2026-11-10-1234-refactor-format-depth-extension-plan.md
baseline: 048c1bc3
status: completed
---

# Report actual postprocess outcomes through one geometry owner

The public report stores identical geometry evidence behind four owning variants. Actual callers
must select an operation-specific getter or a general geometry getter. A Normal request that
preserves normals but generates tangents publishes a changed result while its normal getter is
absent. This is an application-interface ambiguity, independent of the measured discarded-report
cost. Replace the representation with the actual three success outcomes: unchanged, geometry and
space conversion. Keep one heterogeneous report for common logging/storage; a generic report
would require extra application enums and type propagation without a demonstrated consumer need.

Expose `PostProcessOutcome::{Unchanged, Geometry(GeometryPreparationReport),
SpaceConversion(SpaceConversionReport)}` through `PostProcessReport::outcome()`. Keep operation,
generations, disposition, resource facts and Scene matching. All geometry entry points construct
the same owner directly from completed selection evidence. Remove the four owning wrappers and
all five universal optional kind getters; do not retain a compatibility route or a second generic
report API. Existing operations and typed failures remain unchanged.

Move useful Normal/Tangent effects onto `PreparedPrimitiveReport`: actual optional Normal mode,
authored Normal/Tangent replacement flags and generated-field IDs. Keep aggregate removed metadata
on `GeometryPreparationReport`, with no invented per-target count. Replace the owning triangulation
wrapper with a borrowed `TriangulationRemap<'a>` from a lowered target. Preserve checked generation/
owner/range mapping, inverse Corner images, Face offsets and source precision. A combined result's
source-field preservation follows actual replacement/removal flags; adding an absent field preserves
existing source values. Direct triangulation preserves authored fields. Remap slices borrow the evidence and remain usable after Scene
destruction while that report lives.

Migrate built-in/facade tests, actual Assets/Scene/fuzz consumers, examples and maintained model/
operation documentation. Preserve literal expectations, including tangent-only changed Normal
requests, individually unchanged rows in a changed selection, precise mapping errors, output IDs,
retained reports and failed original Scenes. Use concise test-only outcome helpers where repeated;
do not add production aliases, compatibility getters or a trait framework. Delete obsolete owning
Normal/Tangent report modules. Main owns production and inline tests; workers have disjoint
consumer/test/document scopes, run no toolchain or sampling, and do not stage/commit/revert others.

Run existing behavior, documentation, strict and independent consumer checks after integration.
Freeze the ordinary binary and compare the same original affected endpoints twice against the
fully qualified 048c1bc3 source, retaining all absolute values/IQRs/oracles and regressions. No
latency or compiler-elimination outcome is assumed from the smaller result vocabulary. Only
measure original native endpoints if they resolve the concrete report execution question. Keep
the parent goal active until final source qualification and actual remaining obligations close.

## Execution result

Implemented one closed three-way outcome, one geometry owner and borrowed remap; deleted owning
Normal/Tangent modules and old optional kind getters. Real consumers/fixtures/docs migrate.
The [measured report](../reviews/2026-11-16-postprocess-outcomes.md) retains the confirmed review
finding, actual failing source-preservation assertion and corrected final 2,887-test run, plus
all doc/strict/consumer checks. Five no-change Prepare paths decrease 0.542–0.939 us beyond both
IQRs in both comparisons while remaining below the unchanged 1 us screen. Current native STL
Prepare has 206 instructions, no report destructor and no VM faults, versus 272/one fault before.
Main OBJ1 Prepare/STL1 Import costs remain unresolved; no full acceptance is inferred.
