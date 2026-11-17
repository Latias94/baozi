# Attribute current persistent GLB32 cost before changing interfaces

In this diagnostic, current GLB32 Import spends about34.5µs in declaration
admission,22.8µs in selected format preflight/normalization,21.0µs in complete
geometry retention, and1.583µs in geometry measurement. The entire measured
Import is92.0/92.104µs. These stage values select a narrower investigation;
they are not normal CLI times or removable savings.

The source runtime is `1d5496ca`, documentation HEAD `43d7af93`. The preceding
[uninstrumented paired callers](2026-11-17-current-first-use-and-throughput.md)
establish that GLB32 has a persistent scaling difference. This packet does not
change any production file or retime Assimp.

## Actual disjoint boundaries

Two initial probes cover admission through typed Document validation and complete
Core geometry retention. They pass92 diagnostic children and four plain
controls,12,864 complete calls and192 analytical/precision boundary checks.
Their GLB32 subsequent medians are34.792/35.396µs and20.8335/21.0625µs inside
91.729/93.052µs whole diagnostic Imports. This leaves enough unassigned work
to justify two further coarse boundaries before selecting an implementation.

The expanded packet uses four probes in an isolated source copy:

- JSON/GLB admission through `Document::decode`, including typed declarations
  and their validation. It ends before selected node/resource/profile preflight.
- Selected format work from `preflight_node_graph` through
  `normalize_document` and destruction of the temporary prepared/document owners.
  It includes source-scope recording, resource/buffer preparation and sparse
  index validation. It ends before `normalized::submit`.
- Complete `GeometryConstruction::measure_with_source_count`, including original
  count, shape, declaration, capacity/work planning and semantic admission.
- Complete `GeometryConstruction::retain`, including directories, descriptors,
  source reads/conversion, numeric/index checks, scalar writes, topology,
  instance links and storage completion.

These bodies are disjoint and do not cover the whole import. Other-domain
construction, remaining adaptation, completion and return transport remain.
Nonborrowing guards retain the original bodies and error propagation.
Duration/count pairs are read/reset after the original endpoint clock; no output
or per-value probe occurs inside the endpoint.

## Repeated complete calls

Use the same four-excluded/128-retained/last complete caller,23 fresh children
per case/round with three excluded,20 retained and two reversed rounds.
Every call creates its actual new input, importer, request, Scene, operation and
report. Each child contributes one median. Both original GLB1 and GLB32 are
unchanged; fields, work limits, precision and normal policy remain unchanged.

The expanded packet passes **92 diagnostic children and four plain controls**:
**12,864 complete calls and192 analytical/precision boundary checks**.
Every standard non-time summary matches the plain current caller, and each
probe reports exactly one invocation per complete Import. The production
originals and isolated inputs remain byte-matched to their manifests.

Microseconds, round one / round two, subsequent-child medians:

| Same diagnostic program | GLB1 | GLB32 |
|---|---:|---:|
| Entire Import | 25.8955 /26.4275 | 92 /92.104 |
| Admission and typed declarations | 9.5835 /9.6875 | 34.45825 /34.51025 |
| Selected format preflight/normalization | 8.1665 /8.4165 | 22.771 /22.75 |
| Geometry measurement | 0.167 /0.167 | 1.583 /1.583 |
| Complete geometry retention | 1 /1.042 | 20.96925 /21.06225 |
| Uncaptured work and probe overhead | 6.92675 /7.126 | 12.3015 /12.365 |

The [72-row CSV](2026-11-17-current-glb32-cost-partition.csv) retains first,
subsequent and last medians/IQRs. Residuals are computed per call before
per-child aggregation, not by subtracting independently aggregated medians.
They include uncaptured real work and measurement overhead. Component medians
are not required to add to the whole median.

## Ownership evidence and next implementation

The bounded current source audit follows the actual retention writer. Each of
the32 primitive descriptors' three attributes invokes `retain_payload`, which
builds a new retained output and restarts its numeric source at offset zero.
The two instances reference the same logical mesh; they do not double these96
attribute payloads. Borrowed accessor/role bindings can be reused, while final
canonical payloads remain separate. Matching provenance is not deduplication.

The current public authoring input expresses reusable readers and whole-mesh
instances, but not a reference from distinct primitive-owned descriptors to one
already retained canonical attribute payload. That is a potential shared data
capability, not a measured savings claim. Only a subset of the21µs retention
span belongs to payload creation. A complete sharing design could also change
outside adaptation work, so this span alone cannot price the complete design.

Geometry measurement is about1.583µs here; it is not the principal persistent
cost. Keep its actual count/shape/budget obligations. The larger declaration
and selected-format spans include real allocation and shared host accounting,
not only lexical parsing or removable validation.

One concrete caller redundancy is separately established. Attribute sorting
and duplicate-pair checks call `ctx.poll()` immediately before `ctx.charge()`.
The latter reaches `OperationInvocation::admit_service_work`, which unconditionally
polls before attempting the actual work charge. No semantic comparison or
untrusted callback lies between the two polls. The bounded cleanup removes only
the explicit duplicate checkpoints and their obsolete cadence counters, retaining
one original charge/control check per actual comparison/pair and the test hook.
It is under separate verification and has no measured benefit asserted here.

This is a shared service-entry guarantee with a glTF caller cleanup. It does not
justify removing arbitrary polls, changing global cause precedence, bypassing
source validation or replacing the JSON parser. The remaining declaration-map
ownership and selected preflight costs require their own complete source cuts.

## Identity and limits

The four-probe diagnostic binary SHA-256 is
`15f2aad4911d6b42851916f83b124bcb39be1a254fd50d7dcd950aa040ff5691`.
Machine-local `current-glb32-warm-{spans,partition}-20261117-*` keeps both
independent packets, manifests, specs, raw observations and verification.
The source auditor's report is read in full and its agent is closed.

Clock, counter, layout and caller-context perturbation remain. No ordinary
speedup, comparison-target completion, new RSS result, archive qualification,
push or PR follows from this attribution packet. The original parent goal
remains active.
