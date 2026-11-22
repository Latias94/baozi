# baozi-postprocess

Controlled operations on validated Scenes, exposed to applications as
`baozi::postprocess` by the [baozi facade](https://github.com/Latias94/baozi/blob/main/crates/baozi/README.md)'s optional
`postprocess` feature. Operations borrow `&mut ValidatedScene` and return
`Result<PostProcessReport, PostProcessRunError>`. A changed success commits only changed domain
owners and a fresh generation into the actual borrowed Scene inside Core, after its original
operation completes successfully. An unchanged success or any returned error leaves the original
contents and generation in the caller's variable. Reports and errors own their evidence independently
of the Scene. Typed completion returns evidence for the already updated Scene, without a new Scene;
Postprocess builds the report without swapping a root or returning a wrong-evidence-kind error after success.

`PostProcessReport` stays nongeneric. Match `report.outcome()` to inspect actual effects:

| Outcome | Owned evidence |
| --- | --- |
| `PostProcessOutcome::Unchanged` | No effects; input and output generations are equal |
| `PostProcessOutcome::Geometry(GeometryPreparationReport)` | One owner for all selected geometry targets and their actual effects |
| `PostProcessOutcome::SpaceConversion(SpaceConversionReport)` | Effective source/target declarations and conversion effects |

Common `operation()`, `resources()`, `input_generation()`, `output_generation()`, `disposition()`
and `matches_scene()` remain available on the report. `operation()` identifies the operation kind
and its input generation or exact primitive target. Callers own the requested options. The report
records execution facts, including actual outputs and resource usage. Triangulation, Normal
generation, Tangent generation and combined preparation all construct the same
`GeometryPreparationReport` directly from selected evidence.

`prepare_scene_triangles` uses the existing immutable topology summary to finish unchanged
when every surface is already a triangle list, no normals are requested, and tangents are
preserved. Such requests consume zero discovery actions and storage, including with a zero
work budget; initial and final cancellation/deadline checks still run. Empty and non-surface
Scenes keep the same constant-time behavior for every option. Other requests walk primitives
in canonical Scene order, lower polygons/strips/fans, optionally generate flat or smooth normals, and apply one
explicit Tangent policy to surfaces. Flat normals use one Face row per output triangle. Smooth
normals use Face rows for nonindexed input or a single indexed triangle after topology lowering.
Other indexed inputs use Vertex rows when the Position domain is fully referenced, smaller than
the Corner domain, and has absent or uniformly nonzero smoothing groups. Remaining shared inputs
use Corner rows. Read the generated field's actual domain; per-corner sampling remains unchanged.
For 0 < V < C, uniform indexed Smooth generation accumulates face contributions directly in vertex
state, preserving source-width arithmetic and finalizing only after all faces. Shared inputs with
unused vertices retain Corner output through their actual indices. Temporary storage and work
follow those real passes; there is no face cache or Corner sort in this route.
Points and lines retain all authored fields, including normals and tangents. Discovery uses no
target lookups or collected selection. Preparation records the observed selection count and
stores payload rows only for primitives that change. Only those replacements enter Core's
admitted selection table; unchanged targets require no ID copy or edit row. Remap backing exists
only for topology lowering.
`prepare_triangles` accepts an explicit primitive ID selection and rejects selected points and
lines. It resolves handles in caller order, reports the first lookup failure before duplicate or
topology errors, and executes valid selections in canonical Scene order.
Both entries plan and reconstruct geometry once and publish at most one generation. Work/storage
budgets and normal orientation are caller choices. Preparation borrows the original generation
until publication, so a failure requires no Scene recovery or replacement value.
Single-target triangulation/normal/tangent functions use this same engine. Polygon triangulation
requires simple planar rings without holes and retains Corner/Face origins. Normal generation
preserves authored normals by default. Whole-Scene coordinate and unit conversion remains a
separate operation. By default it requires scaled lengths to fit their retained scalar widths
exactly. `LengthRounding::Allow` enables finite per-field rounding. Positions and node
translations can then round independently and change world placement.

```rust
use baozi_core::ValidatedScene;
use baozi_postprocess::{
    PostProcessControl, PostProcessReport, PostProcessRunError, TrianglePreparationOptions,
    prepare_scene_triangles,
};

fn prepare(scene: &mut ValidatedScene) -> Result<PostProcessReport, PostProcessRunError> {
    let report = prepare_scene_triangles(
        scene,
        TrianglePreparationOptions::default(),
        PostProcessControl::default(),
    )?;
    assert!(report.matches_scene(scene));
    Ok(report)
}
```

In a changed `Geometry` outcome, `field_effects()` counts actual Normal and Tangent writes,
replacements and Tangent removals. A replacement also counts as a write. A Tangent-only
edit reports zero Normal writes. `selected_target_count()` and `removed_metadata_entries()`
describe the whole selection. For field-level details, call `resolve_primitive(scene, input_id)`
and read the actual field and its ID from the final Scene. Callers can record these values if
they need per-target history after the Scene is dropped.

`remaps()` lends `TriangulationRemap<'_>` views for the primitives that lowered topology.
`corner_origin()` and `corner_images()` retain
the forward and inverse Corner relation, including repeated images; `face_range()` and
`face_origin()` retain contiguous Face ranges, including empty source ranges. Queries reject
foreign generations or primitive owners with `TriangulationRemapError::ForeignOwner`, and invalid
indices with `OutOfRange`. `source_corner_origins()` and `source_face_triangle_offsets()` return
slices borrowed from the report, so they can outlive the temporary view and either Scene while
the report lives. Vertex identity/order and source precision are preserved. Direct triangulation
preserves authored fields; a combined result's `preserves_source_fields()` reflects actual
replacement or removal. Adding a previously absent field preserves existing source values.
`invalidates_bounds()` declares an effect without creating a cache.

For whole-Scene preparation, `resolve_primitive` also resolves retained points and lines in
the accepted generation. The constant-time `scene.topologies().has_surfaces()` query lets empty
and point/line-only Scenes return unchanged between initial and final control with zero work
actions, allocation or canonical publication.
On error, the original target IDs remain valid for the preserved Scene. The report owns actual
Corner origins and Face offsets independently of Scene lifetime and later edits. Resource
evidence copies attempted/completed work and live/staging storage peaks from the original completed
operation, without a dimension snapshot backing. Dispositions, generations and remap slices describe
the actual result. The current work contract is `typed-scene-preparation-actions/v1`.
It counts actual planning, changed-domain writes, metadata closure and typed evidence copying;
removed whole-Scene reconstruction has no synthetic replacement charge.
Preparation writes each actual replacement directly into the admitted Core selection table.
Each row owns the triangle origins, face offsets and generated fields it needs, with their
original capacity reservations. Core adds the computed mapping to that row and uses it for
dependency checks, writes and detached evidence. The public report keeps the complete
selection count observed by preparation. The selection table uses the same operation's scratch
row for its backing, charging both backings during growth. Terminal completion requires the table's
reservation to be released.
The selection plan resolves each captured target once against its actual geometry,
deformation and generation. In canonical replacement order it checks that target's
morph and primary-field dependencies, records dependency indices in the same primary
descriptor actions, looks up only its selected UV, then validates shape and maps outputs.
Each target finishes before the next starts, so an earlier malformed shape precedes a
later invalid target or dependency. Dependencies still precede shape within one target.
The public explicit-selection path continues to resolve every requested ID in caller
order before duplicate or topology rejection. The removed whole-selection source
qualification traversal contributes no work actions or cancellation polls; attempted
and completed prefixes reflect the actions that actually execute under the same v1 contract.

Generated fields keep that same allocation through canonical publication. Core
checks the actual finite/unit/sign constraints in its existing bounded writer,
flattens the original array Vec without copying and transfers its admitted bytes
from scratch into the existing pending output root under one storage guard.
The destination limit is checked before either owner changes; aggregate live
bytes do not increase merely because ownership moves. The field's shared header
remains a real admitted allocation. Failure destroys partial fields before root
accounting is released, and every returned error preserves the original Scene.
No borrowed generated-payload reconstruction or compatibility route remains.
The captured generated buffer uses the existing physical storage owner without
accounting-label parameters. Geometry and metadata plans borrow model data;
the original invocation retains its actual budget types and admission rules.

Read-only discovery carries the first changed primitive's field binding into
owned numerical preparation. The original operation starts while the Scene is
borrowed immutably; only after those borrows end does it attach the mutable Scene
for checked construction and completion. Ordered target IDs keep ordinary public
lookups without a selection allocation. Unordered targets keep the same sorted
reference backing through preparation, with its actual capacity covered throughout
the transfer into original-operation scratch accounting. Unchanged targets contribute to the
observed selection count without a retained ID mirror, prefix backfill or Core edit row.
Summary and all-unchanged requests still create no canonical operation.

All multi-target topology, Normal and Tangent preparation uses the same source-bound private
`graph::construct_selected_edit` constructor. Its concrete changed-owner root contains Geometry
and the actual Profile changes. It owns the `GeometrySelectionPlan` writes, leaves unchanged
domain owners in the actual Scene and carries direct Attribute origins with their descriptors.
Generated fields have no origin. Other origin domains and source inventories remain unchanged;
if metadata owners require a profile-state rewrite, only its actual metadata references close
against the destination. Geometry checks, morph/base dependencies, source precision,
metadata remapping and real Corner/Face correspondence remain mandatory. Direct
origins identify declarations; generated fields have no invented source or permanent
operation history. Preserved mesh/material/instance columns and unchanged node/spatial, appearance,
deformation and animation owners need no repeated relation loops, sizing or scratch initialization;
removed actions contribute no fabricated consumed work. Remaining actions still require admission
under the original cumulative Core and Operation limits. Scene-space conversion keeps its
exact source binding, complete source preflight and checked actual writers. Those private writers
preserve reference columns and qualify new values; the operation does not repeat the conversion
over its output or replay Fresh destination relations. Fresh Profile writers
qualify references against complete actual domain tables; Space leaves those exact owners in place.
Neither repeats that source/origin/metadata scan at the final relation boundary. Selected metadata
rewrites still close new owner coordinates against the actual destination.

Geometry retains its mesh/instance/text directory separately from current primitive/attribute
fields. Adding a builtin Normal/Tangent retains the unchanged directory in place and builds current field
descriptors; unchanged Position/UV/index payloads retain their original allocation. Actual named
declaration removal compacts text and rebases surviving names. Topology lowering builds affected
Corner/Face fields from actual origins while sharing Vertex fields. Replaced numeric fields are
not retained through an ancestor geometry root. Import and Space use the same field storage and
ordinary typed slices.

Scene domain headers are ordinary inline values; immutable fields use fallible
`SharedOutputStorage<T>` backed by `Arc<T>`. A geometry candidate keeps one
`StoreBuiltOutput<SelectedSceneChanges>` root through construction, evidence creation,
rollback, final control and retirement. It carries Geometry and optional Profile state/metadata
owners, without slots for other domains. Space conversion keeps its broader
`StoreBuiltOutput<SceneTableChanges>` root and its own concrete construction/completion path.
Its factories extend the original reservation before effects and settle their own actual
contributions while preserving nested child contributions. Candidates stage only
actually changed owners. Appearance payloads and profile sources remain in the Scene and have
no edit slots. No complete replacement Scene or shared unchanged domain headers are constructed.

Canonical execution uses one `SceneEditTransaction` that owns the actual `&mut ValidatedScene` and
its original operation for construction, evidence copying and consuming completion. Action callbacks
and builders use short read borrows of that stored source that cannot escape. Space resolution
occurs inside `build_space` under that same source borrow, without a detached resolved request or
duplicate pointer certificate. Generation-qualified targets and actual domain relationships remain
checked. A heap selection belongs to the same operation's live scratch. A Space candidate keeps its
original operation origin.

Scratch and all input-sized construction, metadata remapping and relation work finish before
terminal settlement. A selected batch retains only changed row owners. While the Scene remains
exclusively borrowed, metered row swaps put displaced owners into that same admitted buffer;
a private guard restores the applied prefix on every rejection or unwind. No sibling directory
is copied. Terminal progress, final polling, extension/control disposal, generation admission,
ledger completion and original resource extraction all succeed before Core accepts those swaps,
installs cached statistics and the fixed remaining domain owners, advances generation and drops
retired owners. Single-row, complete changed coverage and whole-space edits keep their fixed
owner replacements. Complete coverage builds only its actual final owner table; it has no
sparse row indices or preterminal row swaps. Single-row planning retains its first changed
selection index instead of rescanning the captured request.
Core consumes geometry selection in `edit_geometry`, which builds changes, admits any topology
remaps and applies reversible swaps in one output execution. Space completes its staged changes
through `complete_space`. Each returns typed evidence for the Scene already updated by Core.
A discovered unchanged result consumes the same transaction without output or a new generation;
the earlier lean selection route consumes read-only control without a canonical invocation. There is no
bind/attach assembly, fallback, encoded evidence root or detached publication proof. Bounded
cancellation, source precision, first trusted runtime cause and storage-first physical release
remain part of the same completion contract.

Accounting uses `Work`, `ScratchBytes` and `SceneOutput` on the original operation. `Work`
records attempted and consumed semantic actions, including delegated Core work. Sharing retained
storage adds no actions or capacity charge for existing source backing. `ScratchBytes` owns
staging and execution buffers. `SceneOutput` owns the candidate's new storage and the topology
remaps that the report will retain. Typed diagnostics identify the dimension that denied work
or capacity.

Each edit admits simultaneous staging, new Scene output and outcome evidence under its own byte
budget, alongside its work limit. Published Scenes and reports retain their storage independently;
later edits use their own budgets without inheriting the original import quota. Aggregate retention
across completed results belongs to the application. A rejected or unwinding candidate destroys
all its new storage before its root reservation is refunded. Only successful consuming completion
of its original operation unwraps the changed values. Completed shared fields live until their
last physical owner ends, without retaining a ledger or control owner. Topology lowering moves
the original triangle and face-origin arrays from scratch to pending output. The report takes
ownership of those arrays on acceptance.
Independent scratch leases keep their actual reservations; `RetainedStorage<T>` drops its value
before attribution through ordinary Rust destruction.
Expected overflow and capacity rejections remain typed;
unused reservations roll back once after their storage is destroyed. Private counter invariant
failures use native Rust panic and mutex semantics. Generation failure and local Ledger completion
failures reject the current output and preserve the caller's original Scene. Unexpected generation
panics unwind normally and destroy the private candidate.

`PostProcessRunError::operation()` returns the same operation identity. `Rejected` owns one
`PostProcessCause` with the actual work and resource observations. Match the cause for
unsupported topology, numerical issues, or the original `ControlCause` or runtime ledger
error. The source chain retains typed errors from lookup, control, storage and conversion.
Later terminal control is available through the resource observations.

`Invocation` owns the original `PostProcessInvocationFailure` and the operation identity.
Its cause distinguishes limits, startup and completion. Inspect `control_cause()` for
observed control details and `preparation_resources()` for any completed discovery prefix.
The complete error can outlive the caller's Scene.

Tangent generation selects a Normal policy and an explicit Texcoord set/domain, preserving
authored Tangents by default. `TangentOptions::new(domain, uv_set, uv_domain)` selects one Normal
domain across the operation. `TangentOptions::unique_normal(uv_set, uv_domain)` instead selects
the sole supported Normal stream per primitive, allowing one whole-Scene tangent pass after
preparation preserves authored Corner normals and generates missing Face normals. Multiple eligible
streams return `PostProcessCause::AmbiguousNormalField` with the primitive and stream count;
an explicit domain resolves that ambiguity. Combined preparation samples generated Face normals by output
triangle, while authored Face normals follow the original polygon mapping during lowering.
Later tangent-only calls select the stored field's actual domain through `TangentOptions`.
The allocation-free Triangle UV Derivative v1 kernel generates
Corner F32x4 or F64x4 according to dependency and replaced-field widths, with `SignInW`,
without cross-face welding or averaging and without a MikkTSpace
compatibility claim. Tangent conventions belong to each attribute; reflection checks every
stream's encoding. Generation rejects degenerate frames and authored morph deltas on the target.
Corner failures during topology lowering return `PostProcessCause::TangentCorner` with the source
primitive, source Corner, output Corner, and the original kernel issue. Kernel Corner ordinals
refer to the expanded triangle list.

The allocation-free `triangle_vertices` reader exposes one complete application tuple
per draw Corner after those operations. Vertex, Corner, and Face fields, influences,
and morph deltas follow the same source-vertex relation. It preserves scalar types and
source identity; it does not deduplicate or allocate output buffers. Applications select
their fields and own the concrete buffers and any collected `0..corner_count` indices.

Scene-space conversion covers geometry, node transforms, skin inverse binds and
corrections, dense/sparse morph deltas, and TRS animation values and cubic derivatives.
Camera/light intrinsic axes compose with the target basis; camera distances and light
ranges scale with units while photometric emission stays unchanged.
Material thickness and signed displacement strength also scale with units, leaving
unchanged encoded-image and text payload owners in the Scene.
Missing source conventions require explicit assumptions. UV-origin changes and
tangent generation are not part of this conversion.

See the [coordinate contract](https://github.com/Latias94/baozi/blob/main/docs/model/coordinate-and-render-conventions.md),
[API tiers](https://github.com/Latias94/baozi/blob/main/docs/adr/0006-public-api-versioning-and-crate-stability-policy.md),
[format support matrix](https://github.com/Latias94/baozi/blob/main/docs/formats/support-matrix.md), and
[repository](https://github.com/Latias94/baozi).

Licensed under [MIT](https://github.com/Latias94/baozi/blob/main/crates/baozi-postprocess/LICENSE-MIT) or [Apache-2.0](https://github.com/Latias94/baozi/blob/main/crates/baozi-postprocess/LICENSE-APACHE), at your option.
