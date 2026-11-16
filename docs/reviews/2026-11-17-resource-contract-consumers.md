# Current application demand and the Import resource contract

The inspected applications and examples independently configure **six of the
52 ResourceLimits fields**: primary, per-dependency and total input bytes,
open assets, live capacity and general work. Import currently has **43 active
dimensions**. No inspected application chooses a geometry operation, source
selection, precision or output layout from a per-dimension Import count.
These are bounded consumer observations, not evidence that the other limits
have no value or can be deleted without replacement.

This is a deliberate product-contract review, separate from preserving every
current knob. The user permits breaking changes and retiring overbuilt
accounting. The parent still requires actual bounded work/storage, source
precision, pre-IO admission, cancellation/first cause and atomic publication.
No production retirement is selected by this consumer inventory alone.

## Actual uses

Source authority is runtime `4491346b`; the reader observes documentation HEAD
`6c12722d`. Later commits in this review unit contain documentation only.
The read-only scope covers the maintained Assets, Scene, renderer and direct
glTF consumers, all six facade examples, four format option declarations,
targeted maintained documentation and the parent requirements. It excludes
unknown downstream applications and an exhaustive producer/test audit.

| Consumer | Independently used policy or result |
| --- | --- |
| Assets workflow and comparison | `max_work_units`, including the real CLI option; operation peak capacity and completed general work |
| Direct-byte example | Primary/total input bytes and live capacity |
| Sidecar example | Primary/per-dependency/aggregate bytes and live capacity; completed work |
| Approved host bundle example | Input/live limits and opens bounded by the approved list; backend authority remains separate |
| Cancellation and diagnostics examples | Cancellation, deadline, progress and retained warning/failure details; no separate diagnostic quota override |
| Assets/renderer | Actual Scene topology, field presence, format identity, output precision and application/device expansion limits; these are not Import budget-row observations |

The configurations are concrete at `tools/consumers/assets/src/lib.rs:89`,
`src/comparison.rs:179`, and facade examples `import_bytes.rs:20`,
`import_memory_sidecars.rs:57`, `import_host_bundle.rs:50`. The examples
demonstrate possible host policies; they are distinguished from independently
deployed external applications. Passing all defaults through an overlay is not
independent selection of every default field.

STL and PLY currently have no typed format options. OBJ's typed option is text
decoding; glTF's is scene selection. Those facts do not remove the separate
public common-limit controls. Typed vertex policies in the independent format
fixture demonstrate a format-owned scalar policy, while its common-limit reads
and charge vocabulary would still need migration if those interfaces retired.

## A real work-coverage limitation

`ImportWorkClass::accounting` routes Tokens, Records, DecodeWork and other
categories to their own rows. `OperationInvocationView::admit_service_work`
updates only the supplied positions; there is no automatic total into
WorkUnits. `StoreResourceUsage` returns the configured general work row,
not a sum of all categories or CPU instructions. Current documentation calls
that observation general work; it must not be relabeled as all import work.

Consequently, removing DecodeWork, GraphWork or another category can remove
its only present admission. A smaller work contract needs an explicit rule
for real scan/copy/host actions, with parser-attempted versus host-completed
semantics, pre-effect admission, rejected prefixes, bounded checkpoints and
no double counting. The existing general-work CLI is not a substitute-coverage
proof. This review supplies no such replacement implementation.

## Conditional retirement scope and protected duties

Thirteen semantic-count dimensions and fourteen fields have no independent
application binding in the inspected scope: Tokens, Records, Meshes, Vertices,
Faces, Primitives, AttributeStreams, Solids, AttributeCells, TopologyCells,
InfluenceCells, MorphCells and AnimationCells. Per-mesh stream count is the
additional field. They are possible universal-contract retirement candidates,
with real current producers and tests, rather than unused implementation.

Retiring them would deliberately remove independently adjustable source-shape
ceilings and their named failure identities. No compatibility or equivalence
claim is made. A smaller interface can be a product reason, but moving required
checks into newly duplicated format-specific machinery could be worse.

Required duties remain explicit:

- glTF geometry stream/cell/topology declarations and selected influence
  declarations can reject before dependency IO. Physical memory alone does not
  cover sparse logical domains or those source-volume decisions.
- Selected extras and source names retain real pre-IO entry/string bounds,
  exact keys, source identity and declared precision.
- Dependency authorization, cache/failure behavior, cycles, depth and bounded
  IO attempts survive any resource-graph policy change.
- Diagnostic/recovery/loss and source-selection evidence retain bounded real
  storage, authorization and useful typed reasons.
- R6's resource-bounded indexed sets, R7's public extension route, R8's source
  domains/precision/lifetimes and R9/U8's actionable failure/atomicity remain.

No complete protection class is shown removable with zero remaining duties.
Tests with tiny quotas are real capability evidence; changing the product
contract requires identifying the protected fact and the owner of its
replacement. Lack of an example override does not make those tests meaningless.
Unknown downstream use, complete producer coverage, full test coverage and
the cost of a replacement remain unverified.

## Current decision

Do not launch a broad quota deletion or another row-layout variant from these
counts. First establish a simpler complete ownership of the retained resource
duties and work units, with explicit intended capability losses. There is no
new runtime candidate, alternate ledger, bypass flag or compatibility backend
in this report. No performance benefit is forecast.

The separate [whole-geometry survey](2026-11-17-geometry-survey-counterfactual.md)
and [single session value](2026-11-17-unique-session-cell.md) experiments both
have zero qualifying repeated gains and remain retired. Their negative prices
do not establish that accounting is free; they prevent selecting those two
implementations as the remaining first-call repair. Current complete
qualification and its unresolved original timing target remain unchanged.
