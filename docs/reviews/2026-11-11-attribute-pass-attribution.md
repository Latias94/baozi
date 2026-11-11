# Price the first geometry attribute pass before moving validation

KTD46 does not justify a new implementation on the present evidence. The existing
first descriptor pass costs about 0.31–0.35 us on the tiny STL/OBJ inputs and 2.67 us
on GLB32, including shape observations and control that still need an owner. This
does not price enough removable work to justify the proposed central-error migration
as a response to the remaining import gap. Accepted runtime stays `ec1ab0e`.

## Concrete duplication and feasible deletion

A source review finds actual equivalence for attribute key order, built-in schema
and Vertex/Corner/Face cardinality between source preparation and actual retained
geometry validation. `validate_primitive` also traverses its descriptors twice and
prepares Position specially between the traversals. It is incorrect to claim that
all source and retained predicates always establish different facts.

A one-pass preparation could retain source range/shape/projection/index and capacity
checks, collect Position counts in the surviving pass, and leave those semantic
predicates to actual central validation. Removing the first traversal and the
Position special-preparation protocol would reduce work. The prepared primitive and
attribute backings remain necessary for the current writer.

This is a vertical change because central currently returns bool/Option. It must
transport exact semantic fields separately from control and retain known projected
cardinality detail. Rejected complete drafts must expose real DraftBuilt, while
partial writes must not. The shared edit callers must preserve any new known detail.
No entire-preflight deletion, new validator, proof graph or inherited unchecked
success is justified.

Finite float pools and primitive-local indices already have closed mutation
boundaries; central does not replay their full values. Polygon/sparse value checks
also have source/central duplication, but their source loops do not execute for
tiny STL or triangle-only OBJ. These are not remaining tiny-path deletion budgets.

The private review at
`.git/baozi-review/format-depth-execution/single-validation-boundary-feasibility.md`
retains the exact predicate/file mapping and safe-writer obligations.

## Current-source measured boundary

One isolated geometry module adds a timer only around the existing first
`attribute_indices.clone()` traversal, including its real descriptor control
actions. Thread-local counters aggregate elapsed time, primitive-pass calls and
descriptors after each timer ends. Once geometry preparation returns, its wrapper
emits the totals and one empty clock observation. No runtime predicate, payload,
work count, allocation or publication path is removed.

The normal worker still executes real complete memory import and its maintained
analytic observation. Four existing cases rotate through three discarded warmups
and 20 retained fresh children each; all 92 pass semantics and precision. No Cargo,
test runner or profiler runs concurrently. This diagnostic is not timing eligible;
its changed code layout, counters and stderr output prevent comparison with ordinary
endpoint totals.

Values are median microseconds (IQR); call and descriptor counts are exact in every
retained observation:

| Case | Complete diagnostic import | First pass | Calls / descriptors | Empty clock |
| --- | ---: | ---: | ---: | ---: |
| STL1 | 197.750 | 0.355 (0.271) | 1 / 2 | 0.041 |
| STL1024 | 257.021 | 0.334 (0.208) | 1 / 2 | Below useful resolution |
| OBJ1 | 243.188 | 0.313 (0.313) | 1 / 2 | 0.021 |
| GLB32 | 758.625 | 2.667 (0.242) | 32 / 96 | Below useful resolution |

Clock observations resolve in roughly 42 ns steps; zero does not mean no cost.
Multiple GLB32 timers contribute overhead. The pass includes required shape and
Position-count observations, so its inclusive duration is a loose opportunity
ceiling rather than a predicted saving. Neither source equivalence nor this small
span supports attributing the hundreds-of-microseconds import difference to these
descriptor checks.

## Identity, correction and cleanup

The diagnostic worker SHA-256 is
`0ece5d6964f957bcad42847341fef093e4e5fc205266fcf6bb13390603615f82`.
Its manifest binds all 1,666 input hashes and the single geometry overlay, checked
before and after building. Source patch, build/collector logs, raw observations,
summary and decision use
`target/review/format-depth-execution/attribute-pass-attribution*`.

The initial build tries to emit through a private sibling module path and fails
before runtime. Its source/build diagnostics are retained separately. The corrected
version emits inside the existing geometry wrapper and adds no visibility seam.
Its own source is restored immediately after freezing the binary; all 1,666
accepted hashes match. No main runtime file is changed.

Do not queue the one-pass/rich-error implementation for this measured opportunity.
Preserve the concrete equivalence result for future design work without treating it
as a performance win. U9 and the goal remain open with the accepted source's 41/41
complete timing breaches, all 41 repeated, and five passing selected RSS checks.
