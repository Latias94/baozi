---
title: Retire the ABI-sized initialized Scene byte quota
type: refactor
date: 2026-11-17
status: implemented
parent: 2026-11-10-1234-refactor-format-depth-extension-plan.md
baseline: 20305d6c2f79985e2880a7e43448338d6ec4a491
---

# Retire the ABI-sized initialized Scene byte quota

Applications keep actual invocation storage budgets and explicit logical
cardinality limits. Remove the additional Core quota computed from private
header sizes and initialized lengths. Format extension authors continue to
submit the same source values through the ordinary authoring interface.

## Decision and authority

The bounded review in machine-local
`core-byte-ceiling-necessity-20261117.md` establishes that initialized bytes
and physical capacity are different quantities. Preserve that report and its
zero-equivalent-cut conclusion. This plan deliberately retires the former
policy; it does not claim that the physical budget reproduces it.

The user's existing authorization expressly includes reassessing source
preflight, table construction and accounting, deleting unnecessary pre-release
policies, and making breaking changes. Under that authority, the main owner
chooses actual physical admission and logical/source bounds as the product
contract. A second quota tied to private Vec/header layout is not retained
as an independent product capability. No additional permission gate or
replacement accounting framework is introduced.

An empty domain can therefore have no newly allocated backing without failing
an artificial header-only canonical-byte threshold. Geometry can execute an
earlier admitted field before a later field's capacity refusal; a known
whole-Geometry initialized-byte denial is no longer promised before every
source callback. Whole-Scene pre-IO byte preflight was never provided by this
quota. Source-specific pre-IO limits and complete-field admission remain.

## Required behavior

1. Keep Import's `max_canonical_payload_bytes`, its physical output dimension,
   the aggregate live-byte ceiling, and Postprocess storage/scratch/evidence
   budgets. Every actual allocation and field source call must still pass its
   existing physical/work admission first. Preserve truthful typed Ledger
   errors, original first-cause precedence and zero publication on refusal.
2. Keep source width, selector/cardinality/product representability, logical
   cells, entity/reference/depth bounds, metadata key/text limits and complete
   original-source qualification. Do not infer a dense sparse expansion or
   remove actual capacity-shape overflow checks merely because byte-only
   arithmetic disappears.
3. Remove `SceneValidationLimits`' canonical-byte field, getter, setter and
   default; all seven domain canonical-byte quotas and estimates; aggregate
   byte metrics/remainder subtraction; and the corresponding private/public
   error variants and projections. No ignored parameter, alias, optional
   mode, cached mirror or compatibility implementation remains.
4. Keep actual `CapacityPlan`, desired capacities, actual returned backing
   calculations, allocator/header admission and reconciliation. Delete only
   arithmetic whose sole consumer is the retired initialized quota. Keep
   semantic counts independently of byte formulas.
5. Remove traversals whose only result served the retired byte formula. Do not
   retain no-op descriptor visits to preserve obsolete numerical work counts.
   Remaining actions keep literal completed prefixes and bounded control;
   update the work-accounting contract and consumers when action totals change.
6. Migrate existing tests and maintained documentation in the same cut. Retire
   assertions solely about this withdrawn policy; preserve every assertion
   about actual storage, source/finite errors, cells, ordering, cancellation,
   remaining literal work prefixes, Validate/DraftBuilt, physical drop and failed edits.
   Strengthen an existing real source-factory fixture for physical denial
   before its first callback if current coverage does not already prove it.

## Execution and validation

Main owns shared policy/metrics/error projection, Import/Postprocess callers,
integration, documentation and all toolchain/measurement. Separate workers own
disjoint domain production and Core test files. They run no Cargo, formatter,
benchmark, trace or nested agent. The working tree starts clean at `20305d6c`.

Compile and run affected Core/Operation/Import/Postprocess tests first, then
the complete workspace, doctests, strict lint, independent consumers and fuzz
checks. A bounded review checks actual source admission, remaining limits,
error propagation and cleanup. Close all agents before measurement.

Use the normal Rust 1.95.0 recipe and original corpus, clocks, fields, precision
oracles and Assimp 6.0.6. Rebuild the committed counts-only `20305d6c` control
through the same absolute isolated source path as the candidate, then restore
only that isolated overlay. The previous normal `5221bb03` remains historical;
do not reuse it as though it contained the count cleanup. Collect
two reversed original 32-memory-path comparisons before deciding performance
claims. A repeat >=1 microsecond direction beyond both IQRs is required for
an improvement/regression claim; retain nominal differences too. Correctness
is mandatory, a qualifying repeated regression requires resolution, and a
neutral complete policy deletion may remain for the declared product reason.

After final source stabilization, qualify that exact source with the original
two complete 110-path rounds, five same-method RSS cases and actual package
consumers. The parent's original timing requirement and 1.2x aspiration remain
unchanged and unachieved until the actual measurements prove them. No language,
threading or principal-latency claim follows from this source decision.

## Implemented result

The [implementation report](../reviews/2026-11-17-retire-layout-byte-quota.md)
records the complete seven-domain removal, maintained documentation migration,
bounded production review and original physical/source obligations. All 2,904
workspace tests/six skips, 29 doctests, strict workspace lint, independent
consumers, fuzz checks, formatting and diff checks pass. The first new test's
capacity-envelope expectation was corrected without a production change;
the original red receipt remains.

Rebuilt exact `20305d6c` and the candidate pass both reversed original
32-memory-path comparisons, with zero qualifying gains or regressions. Keep
the complete policy retirement for the declared product reason; it does not
resolve the main latency difference. The candidate is ordinary SHA-256
`f93af958a7a31b34531eda1aa2426c1ee01db1db4d0c5a041975e98a62bd2fb6`.
The [current full qualification](../reviews/2026-11-17-layout-byte-quota-qualification.md)
now passes all original model/precision oracles in two complete 110-path rounds,
the five same-method RSS cases and actual package/consumer execution. Ten
archives match all 443 Rust members; twelve feature configurations execute.
Timing remains above 3x in four paths per round, with the same three repeating;
42 paths per round exceed 1.2x. The parent goal remains active.
