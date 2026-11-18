---
title: "Carry one typed cause through postprocess settlement"
type: refactor
date: 2026-11-18
baseline: 3d62e3658f84b6f6a171f8be68ea3d9c8eb0ae30
status: complete
---

# Carry one typed cause through postprocess settlement

The direct normal and tangent entries erase the actual unsupported topology
when they project the common preparation error into their own enums. The
invocation error also omits the requested operation. Use the existing
`PostProcessOperation` in both success and failure. Produce one `PostProcessCause`
at each validation or numerical adapter and carry it through the original
consuming completion.

`PostProcessRunError::Rejected` owns the operation, cause and actual resource
observations. `Invocation` owns the operation and the original startup or
finalization failure. Use the shared runtime and control types to retain detailed
source errors. Polygon, Normal and Tangent numeric contexts remain typed.
Preserve the invocation's discovery prefix and a later terminal control
observation. Rejected or cancelled edits keep the original Scene.

Delete the five outgoing failure wrappers, the separate private edit cause,
and the geometry operation projection. The shared completion path uses the
original typed body cause or the terminal class and code available from the
runtime. Keep the source-bound transaction and its rollback guard.

Exercise the existing unsupported-polygon and zero-storage cases with the
operation and precise cause. Verify the public budget diagnostics, actual
topology admission, late cancellation, numeric payloads, and complete error
source chains. Migrate the built-in consumer and fuzz matches to the shared
types. Qualify the resulting shared source against the parent plan.

The implementation and source qualification are complete. The report records
2,936 workspace tests, 29 doctests, strict lint, independent consumers, ten
archives and the complete timing and RSS results. Three small-input timing
paths remain above 3x. [Implementation and measurements](../reviews/2026-11-18-single-postprocess-cause.md)
