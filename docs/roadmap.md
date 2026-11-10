# Baozi Roadmap

This roadmap states product direction and records the completed A–H library-delivery sequence. The
[delivery plan](plans/2026-10-29-001-refactor-library-delivery-plan.md) owns its scope and acceptance;
the [delivery progress](reviews/2026-10-29-delivery-progress.md#completed-ah-delivery-2026-10-31)
records exact executed target/profile evidence. The [2026-10-29 review](reviews/2026-10-29-library-state-review.md)
remains the starting observation. Format maturity, native release registration, and publication
remain separate decisions. The former U4 execution sequence is superseded history.

The [2026-11-01 Assimp comparison](research/2026-11-01-baozi-assimp-gap-analysis.md) reviews the
implementation baseline and its gaps. The adopted
[asset workflow plan](plans/2026-11-01-001-feat-asset-workflow-expansion-plan.md) prioritizes
current-profile fidelity and application consumption. Its
[implementation review](reviews/2026-11-01-asset-workflow-expansion.md) records the completed six-unit
initial tranche and exact local verification; it does not reopen A–H.

The [first-release usability audit](reviews/2026-11-01-first-release-usability-audit.md) identifies
the remaining correctness and application-interface gaps. The reviewed
[first-release maturation refactor](plans/2026-11-02-001-refactor-first-release-maturation-plan.md)
completes eight units: independent integrity repairs, precision-preserving geometry, owned glTF
decoding, selected-geometry transactions, public navigation/material semantics, complete static and
animated consumption, and local qualification of the resulting package graph. The
[execution record](reviews/2026-11-02-first-release-maturation.md#u8-immutable-source-portable-qualification)
binds the corrected source to actual host tests, unchanged archives, WASI runtime/snapshots,
browser compilation and bounded sanitizer runs. Registry availability and target promotion
retain their separate release gates.

The [current Assimp comparison and recommended route](research/2026-11-02-baozi-assimp-comparison-and-roadmap.md)
uses the completed U1-U8 baseline. The user subsequently chose further development before publication.
The [pre-release evolution plan](plans/2026-11-02-0923-refactor-pre-release-evolution-plan.md)
now owns that finite development tranche, including equivalent-task Assimp time/memory benchmarks,
typed material cleanup, selected glTF mappings and concrete rendered/device output.
This changes the release sequence without invalidating the prior candidate's scoped evidence.
Completed precision, navigation, batch preparation and consumption work must not be inferred missing
from the historical audits above.

The [November 3 comparison and next steps](research/2026-11-03-baozi-assimp-next-steps.md)
updates the delivered feature/interface baseline and actual Windows/Linux Assimp measurements.
The [final qualification](reviews/2026-11-03-final-pre-release-qualification.md) owns current
execution status. Subsequent work starts with an ordinary external caller, remaining measured
import costs and one demonstrated workflow blocker; new producer/export profiles follow their
named use cases. This tranche does not make every Assimp capability a release requirement.

The [existing-format depth and extension plan](plans/2026-11-10-1234-refactor-format-depth-extension-plan.md)
now owns the current development direction against the pinned Assimp 6.0.6 control. It deepens
STL, OBJ/MTL, PLY and glTF/GLB through the same public parser and authoring path used by an
independent test format. Pre-release interfaces may change and replaced implementations are
removed. The plan's complete-workflow timing and memory targets remain execution criteria;
intermediate improvements are not final qualification. Additional production formats follow
this depth work.

## Product Direction

Baozi is trusted, fidelity-preserving, engine-neutral 3D asset ingestion and offline compilation
infrastructure for Rust ecosystems. Its differentiation is not the number of filename extensions it
can open. It is the combination of:

- one usable, typed, immutable Scene lifecycle;
- bounded and attributable resource use for untrusted inputs;
- explicit loss, provenance, source scope, and successful-input evidence;
- explicit, deterministic postprocessing with useful geometry operations;
- format-profile maturity backed by reproducible evidence; and
- engine-neutral output suitable for runtime loaders, editors, and offline cookers.

Baozi may use narrow native or isolated adapters when a format cannot be implemented safely and
economically in pure Rust. Decoder ownership, failure containment, and canonical semantics remain
Baozi-owned. Assimp is a compatibility and differential oracle, not the production architecture.

## Completed Library Delivery Sequence

### 1. Repair Basic Execution and Source Fidelity

Normal-stack Windows triangle import, ordinary host-unwind cleanup, stable registered identity,
and executable examples establish the baseline. Specific reproductions and public behavior tests
cover the repaired OBJ/PLY data-discard paths, legal short reads, quadratic validation, repeated
cache-hit hashing, and live-memory accounting gaps.

The unpublished status permits replacing the responsible architecture. API compatibility and the
private shape of the current state machine do not justify retaining a defective design.

### 2. Deliver Typed Consumers and Simplify Scene Storage

Borrowed views expose geometry, material, hierarchy, instance, deformation, and animation values.
The independent consumer reads actual data; snapshots remain test/debug evidence. Plugin authoring
uses default document provenance and useful validation errors.

Private typed tables and immutable payloads replace generic Scene records and duplicate validation
projections. The cutover proceeded from node/geometry through each consumer's remaining domains,
deleting each replaced implementation. Operation mechanisms retain allocation admission and
lifetime-bound charging; core owns Scene semantics. The affected architecture decisions describe
the delivered implementation boundaries.

Node, geometry, profile, spatial, deformation, animation, and appearance now use retained typed
owners under one Scene root. The remaining private record directory contains revision/count fields
only. Fresh builds, central validation, public reads, snapshots, and unchanged edit sharing use those
same owners; each replaced codec and validation projection is deleted with its cutover. The
completed delivery plan and progress record carry the measured costs and final product acceptance.

### 3. Complete glTF/GLB and Useful Geometry Processing

The selected glTF/GLB profile is source-admitted through `format-gltf` and `all-formats`, using a
private maintained decoder. It includes selected-scene PBR assets in GLB and external-resource forms,
skins, morphs, and TRS animation. The [exact profile](formats/gltf.md) defines its supported slices
and explicit restrictions; source admission does not assign format maturity or publication readiness.

Concrete triangulation, Flat/Smooth normal generation, and explicit coordinate/unit conversion use
transactional edits. They preserve winding and attribute-domain remaps, require authority for
declared loss, and return the original immutable Scene on ordinary failure.

Whole-Scene space conversion now covers geometry, authored nodes, skin matrices, morph deltas,
TRS curves and derivatives, and camera/light definitions. Complete intrinsic camera/light axes
compose without changing node hierarchy. Supplemental material thickness and signed displacement
strength scale with units while unchanged encoded-image and text payloads remain shared.

The allocation-free `triangle_vertices` reader exposes one complete application tuple per draw
Corner, preserving Vertex/Corner/Face fields, influence rows, and primitive-qualified morph reads.
Applications select fields, allocate their concrete buffers, and may collect the implicit
`0..corner_count` indices; equal tuples may repeat. The independent consumer constructs and checks
owned vertex/index buffers through this workflow. Verified increments and target/profile evidence
are recorded in the [delivery progress](reviews/2026-10-29-delivery-progress.md).

### 4. Reduce Governance and Prove Distribution

Retain meaningful compiler-boundary, ownership, budget, failure, filesystem-race, and sanitizer tests.
Remove test-source hashes, AST-shape proofs, dead collector features, and repeated metadata scans.
Use a short behavior-to-test index, retained fuzz corpus, and a few explicit growth workloads. Do not
reintroduce retired `u4c-metrics` infrastructure.

Update dependencies in focused changes with relevant semantic/platform checks. Run independent
consumers against unpacked packages and supported targets. Finish licenses, notices, examples,
feature coverage, and exact profile claims before release. External attestation, signing, and cache
identity require a real distribution consumer; they do not precede basic library usability.

Formats gain maturity only through their exact tested profiles. Neither an ADR, a parser crate, nor
a passing snapshot alone constitutes supported format behavior.

Public facade features now describe only portable library capabilities. Native runtime IO and
repository capture live together in an excluded unpublished candidate workspace and compose through
the public `AssetIo` interface. Core adapters share an unconditional hidden integration namespace;
private constructors and single-use ownership enforce publication instead of Cargo feature union.
Historical internal execution rails that serve fault tests are compiled only for tests, and unused
projection/collector helpers are removed. The delivery progress records the corresponding source
and behavior qualification; this structural separation does not promote native support.

## Real-Asset Integration After A–H

The delivered follow-up increment validates the API against unchanged upstream assets through the
[standalone offline consumer](../tools/consumers/assets/README.md). Its pinned corpus covers static
texturing, interleaved storage, shared instances, skeletal TRS animation, and morph animation, plus
explicit selected-profile and numeric-policy rejections. The application owns extracted buffers
after Scene destruction; there is no second canonical Scene or automatic source repair.

Real assets exposed a false coupling between tangent construction and handedness encoding. Those
facts are now independent, and glTF declares its defined encoding without inventing a construction
algorithm. Consumer normal generation establishes CCW numeric winding first, then applies any
requested final winding. glTF's positive-Z asset front is declared independently from Baozi's
negative-Z-front target and camera-local viewing axes. These changes keep source facts and
operation preconditions explicit.

The [integration record](reviews/2026-10-31-real-asset-consumer.md) binds these changes to actual
Windows and Linux/WSL execution and separates advisory memory/timing measurements by scope.

Keep stage time, allocator requests, operation ledgers, and process RSS distinct and advisory. Extend
the corpus when a real caller supplies a missing profile, record its exact preservation/rejection
behavior, and minimize each discovered regression. Selected glTF extras now use source-object-owned
exact JSON metadata and borrowed public readers, including objects without one canonical entity.
The unchanged multi-primitive morph fixture covers their survival through edits and application
extraction, as recorded in the [metadata integration review](reviews/2026-10-31-source-object-metadata.md).
That increment has six successful assets and one named `SimpleSkin` numeric-policy rejection.
The subsequent expansion adds unchanged CesiumMan as a seventh successful asset, with source-derived
geometry, all 19 bind matrices, influence rows and every key of its 57 animation channels checked
after edits and Scene destruction. Latest verification and its platform/revision limits belong to
the corresponding review; the older A–H hosted result does not qualify later code automatically.

## Asset Workflow Expansion

The [asset fidelity and consumer plan](plans/2026-11-01-001-feat-asset-workflow-expansion-plan.md)
implements accepted PLY color semantics and MTL texture options, deterministic indexed application
buffers and public owner-to-source provenance reads. Recognized omissions in its bounded OBJ/MTL/PLY
branch list require explicit source-semantic loss authority. Clamp-on retains canonical Decal
coverage rather than an unspecified border color. Larger workloads and one bounded edit-lifecycle
fuzz target validate those workflows; exact completed observations and their limits are in the
[expansion review](reviews/2026-11-01-asset-workflow-expansion.md).

The initial tranche is complete: Windows workspace tests pass 2,482/2,482, Linux release scale
regressions include 98,304/393,216 Corner grids, five workloads have three fresh normal observations
plus separate allocation measurements, and the Linux ASan lifecycle target completes smoke,
1,803 seconds of campaigning and a 126-second saved-corpus resume. The current implementation has
no newly executed hosted/platform matrix or maturity/release promotion. At that revision,
shared-primitive measurements identified repeated single-primitive edit work. The later maturation
refactor replaces that loop with one selected preparation transaction and reconstruction.

Tangent construction/encoding declarations now belong to each Tangent attribute, and explicit
single-primitive Triangle UV Derivative generation is implemented. Read-only base-pose world
transforms and static instance/Scene bounds are also
[completed](reviews/2026-11-01-base-pose-world-queries.md), preserving the existing typed Scene
architecture. All seven glTF primitive modes are now preserved, with strict draw/index validation
and [explicit borrowed list consumption](reviews/2026-11-01-gltf-primitive-modes.md).
Sparse accessors, complete influence sets, explicit scene selection and typed unlit materials are
also complete through the [follow-on slices](plans/2026-11-01-001-feat-asset-workflow-expansion-plan.md#ordered-follow-on-candidates).
The [maintained dependency closure](reviews/2026-11-01-native-dependency-closure.md) removes native
root patches and rehearses real archives on Windows and Linux. Device draw limits remain a
concrete consumer candidate.

The [first-release usability audit](reviews/2026-11-01-first-release-usability-audit.md) identifies
correctness and caller-workflow gaps that must precede publication. The reviewed
[maturation plan](plans/2026-11-02-001-refactor-first-release-maturation-plan.md) supersedes the
earlier usability implementation plan. It replaces the owning glTF forks with a metered document,
preserves F64 geometry, consolidates selected edits into one publication and completes static and
animated application output. The fork cutover reduces the portable closure from twelve packages
to ten. All eight local units are complete at source `6fb9112`; the
[maturation review](reviews/2026-11-02-first-release-maturation.md) and
[candidate record](release/portable-0.1.0-candidate.md) retain exact verification boundaries.
Local archives and configured CI do not establish public registry availability
or target promotion. The first canonical train is verified through a registry-only consumer before
retiring the placeholder 0.0.1, following [release policy](contributing/release-policy.md).
The planned concrete renderer belongs to the pre-release evolution tranche below. Exporters,
automatic recovery, native registration and a generic asset compiler remain separate work.

## Pre-release Evolution Before Distribution

The [reviewed development plan](plans/2026-11-02-0923-refactor-pre-release-evolution-plan.md)
replaces the earlier release-first recommendation with five bounded milestones.
It permits breaking changes and deletion of replaced paths while preserving the existing correct
ownership, precision and resource contracts.
The [plan review](reviews/2026-11-02-pre-release-evolution-plan-review.md) records its independent
design review; implementation and comparative measurements have not run yet.

| Milestone | Deliverable | Boundary |
| --- | --- | --- |
| Baseline | Fixed Baozi/Assimp probes, semantic equivalence checks and actual B0 timing/Linux peak RSS | Establish before production changes; keep stage time, process memory, heap profiling and Baozi ledgers distinct. |
| Semantics | Numeric-policy adjudication, typed factor groups, emissive strength, clearcoat/sheen and punctual lights | One material authority; complete selected resource/source closure and public consumer behavior. |
| Application | A concrete wgpu example, device limits/remaps and explicit supported deformed shading | Graphics/pixel codecs remain application dependencies; real backend readback is separate from compilation. |
| Canonical cutover | Quantized glTF attributes, owned draft revisions rebased to v1 and obsolete paths removed | Keep crate `0.1.0`, external standards/dependencies, runtime identities and historical evidence accurate. |
| Measurement and qualification | Profile demonstrated hotspots, compare unchanged B0/B1 tasks and refresh final source/package evidence | No invented performance-win target, implicit native promotion or publication. |

MikkTSpace is the first gated algorithm follow-up: select a reference-compatible backend only after
its precision, workspace, work, cancellation and full-feature portability can be established.
Further material lobes, a demanded compression codec, one FBX or VRM producer profile, GLB export
and native distribution retain the separate entry conditions in the plan.
They are not all mandatory before the first canonical release.

The comparison report must show per-case success/rejection, precision and requested work alongside
raw time and memory samples. No comparative performance results exist for this new plan yet.
Actual publication returns to the existing release policy after this development tranche and remains
a separately authorized action.

## Format Priorities

Format work begins only when it strengthens a current architecture or product goal.

| Priority | Format or profile | Role |
| --- | --- | --- |
| P0 | glTF 2.0 / GLB | Core game, editor, and offline-pipeline profile; GLB is the preferred single-file path. |
| P0 | OBJ / common MTL | Static-model, debugging, and legacy-toolchain profile without promising every MTL dialect. |
| P0 | PLY mesh and PLY point cloud | Two explicit scanning/tooling profiles rather than one ambiguous capability. |
| P0 | STL | Manufacturing and regression baseline; not the default game-content format. |
| P1 | VRM 1.0 | A glTF profile, not an independent parser architecture. |
| P1 | Binary FBX 7.x game profile | Optional isolated ingestion after the existing typed-consumer and processing workflows are usable. |
| P2 | Resolved USD stage | A composed Scene snapshot profile, not a claim of complete USD implementation. |
| P2 | BVH / PMX / VMD | Demand-driven motion-capture and avatar profiles. |
| P3 | Collada | Demand-driven legacy migration only. |

`.blend` is handled through a pinned, isolated Blender conversion workflow rather than direct parsing.
Alembic requires a separate time-sequenced geometry model and remains out of scope for the current
Scene IR. 3MF is considered only if Baozi deliberately enters manufacturing workflows.

## Later Product Work

Exporter infrastructure follows ADR 0038 only after registry identity, transactional sinks, loss
evidence, feature membership, and package gates are complete. Persistent caching, dynamic plugins,
third-party passes, C ABI support, out-of-core Scene storage, and standalone skeleton models remain
demand-driven. Each requires an Accepted decision only when it changes an existing public or durable
architecture contract.

## Success Metrics

| Metric | Target |
| --- | --- |
| Basic usability | Independent consumers run on normal platform stacks; normal drop and ordinary unwind release healthy owned allocations. |
| Canonical lifecycle | Typed public reads and central validation use one Scene path; completed cutovers delete replaced storage and adapters. |
| Resource safety | Actual work and overlapping live allocations follow the declared limits; terminal evidence remains bounded. |
| Evidence integrity | Direct behavior tests, bounded corpus growth, and explicit workload results are reproducible. |
| Semantic fidelity | Known source loss requires authorization and evidence; numeric precision and authored representation are preserved. |
| Format honesty | Support statements describe exact verified profiles and named evidence authority. |
| Engine neutrality | Packaged downstream consumers can ingest canonical output without a Baozi-specific engine runtime. |
| Release readiness | Locked package consumers, licenses, notices, and executed target/profile checks pass independently of ADR status. |

## Primary Risks

| Risk | Mitigation |
| --- | --- |
| Architecture work delays usable features | Deliver typed consumption first and migrate domains in bounded cuts tied to actual consumers. |
| Old and replacement paths diverge | Keep one production path per completed domain and delete obsolete implementations in that cutover. |
| Resource accounting diverges from live data | Bind reservations to actual allocation owners and test overlapping lifetimes, cache hits, short reads, and ordinary unwind. |
| Format breadth outruns evidence | Promote exact profiles only after corpus, fuzz, malformed, limit, facade, and provenance gates pass. |
| Infrastructure becomes architecture | Remove source-shape proof systems; require concrete risks and bounded behavioral checks for every replacement tool. |
