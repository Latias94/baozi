# Reading a Validated Scene

`ImportReport::scene()` borrows the single immutable `ValidatedScene`. Its domain views do not copy
payloads or allocate. Keep the report alive while using its views, names, or scalar slices. Snapshot
capture is a separate bounded diagnostic operation and is not required to consume an imported model.

## Geometry and placements

Start with `scene.meshes()` for reusable geometry or `scene.mesh_instances()` for placements. Each
instance follows directly to its `mesh()` and `node()`. A logical mesh owns an ordered primitive
range; it can contain different topologies and material bindings.

`scene.topologies()` returns a `PrimitiveTopologies` set of the kinds present in actual primitive
rows, including empty primitives. `contains(TopologyKind)` checks one kind, `has_surfaces()` checks
for triangle lists, strips, fans or polygons, and `is_empty()` means there are no primitive rows.
These queries are constant-time and allocate nothing. They describe topology presence rather than
nonempty draw counts; an empty TriangleList still contributes TriangleList to the set.

`primitive.topology()` describes the retained stream. Import does not silently triangulate polygons,
strips, or fans. `polygon_face_sizes()` gives each polygon's number of corners. `indices()` returns
`Option<&[u32]>`: absence denotes the validated implicit stream, and `Some(&[])` preserves an
authored empty stream. Vertex, Corner, and Face attribute domains remain distinct.

Use `positions()`, `normals(domain)`, `texcoords(set, domain)`, or
`attribute(AttributeSemanticRef, domain)` to find a primitive attribute. Position uses the Vertex
domain; other lookups require the complete semantic/domain key because one primitive may retain
distinct Vertex and Corner streams for the same semantic. Lookup is linear in that primitive's
attribute count. Iteration retains borrowed namespaced custom semantics instead of allocating a
name for each read. A custom key exposes `namespace()`, `local_name()` and `as_str()`;
its local name preserves the source spelling, so `_TEMPERATURE` and `_temperature` differ.

`AttributeData` distinguishes dense and sparse F32/F64/U32/I32 payloads. Dense `values`
are tightly packed scalars with an explicit lane count. Sparse payloads expose sorted logical element
indices, one explicit element per index, and one default element. `AttributeRef::len()` includes
implicit defaults. Applications must choose how to consume these representations; readers do not
implicitly densify or reduce precision. Position, Normal, Tangent, Texcoord and Color streams retain
their admitted F32 or F64 width independently; custom F64 PLY data also remains F64.
Normals can occupy the Face domain, including source STL facets, without expanding one value
per vertex. Explicit tuple readers and geometry edits follow that domain's face origins.

`attribute.element(index: usize)` selects one logical element as
`Option<AttributeElement<'scene>>`. `AttributeElement::F32`, `F64`, `U32`, and `I32` contain borrowed
scalar slices of exactly the attribute's lane count. Dense selection is O(1); sparse selection is
O(log explicit count), borrowing either the explicit value or the retained default. An out-of-range
index returns `None`. F64 precision, integer values, signed zeros, and scalar bits are unchanged.
The original `attribute.data()` remains available when source sparse representation matters; an
element read does not create or retain a dense expansion. Attribute inspection and element reads
borrow the resolved descriptor; the selected scalar slice keeps the Scene lifetime even after a
temporary descriptor view is dropped.

`attribute.tangent_conventions()` returns `Some(TangentConventionsRef { basis, encoding })` for a
Tangent attribute and `None` for every other semantic. Each semantic/domain stream owns its own
declaration. `TangentBasisRef` describes the construction algorithm; `TangentEncodingRef` describes
bitangent reconstruction. Both preserve explicit unknown values and borrow any namespaced schema
identity from the Scene. A missing Tangent attribute has no declaration; an existing Tangent with
unknown conventions still returns `Some` with both facts unknown. Readers do not infer either fact
from four-component values, normals, UVs, materials, or scene space.

Custom importers declare these facts on `GeometryAttributeAuthoring` with
`.with_tangent_conventions(TangentConventions { basis, encoding })`. Tangent constructors default
to `TangentConventions::UNKNOWN`; conventions belong to that descriptor rather than a Scene-wide
default. The selected glTF profile declares an unknown construction algorithm and `SignInW` on each
imported base Tangent attribute.

## Triangle preparation

`baozi::postprocess::prepare_scene_triangles` prepares an entire Scene in canonical order without
collecting primitive IDs. It lowers surface topologies and applies the requested Normal/Tangent
policies to surfaces. Points and lines retain their topology and authored fields. A Scene with no
surfaces returns unchanged after control closure. If all surfaces are already triangle lists,
normals are not requested, and tangents are preserved, the existing topology summary also returns
unchanged with zero discovery work and storage. Initial and final control still run, including
with a zero work budget. Mixed Scenes use one atomic transaction when an edit is needed, and
unchanged selected primitives receive the final generation when another primitive changes.

`baozi::postprocess::prepare_triangles` accepts a slice of current-generation primitive IDs and
one finite request. `TriangleLowering::Lists` lowers polygons, strips and fans; optional
`NormalOptions` and `TangentPolicy` then generate or preserve the requested fields. One admitted
geometry reconstruction and its checked constructor publish at most one new generation. Work and
storage caps come from `PostProcessBudgets::max_work_actions` and `storage_bytes`. Resource
evidence exposes attempted/consumed work actions with its explicit `work_action_contract`;
normal operations and bounded Copy chunks use `typed-scene-preparation-actions/v1`, with delegated
core/terminal units on the same ledger. Retained handle cloning adds no separate numerical actions.
Generated normal/tangent qualification and writes
process at most eight vectors per action.
Unchanged primitive topology and attribute payloads share their existing immutable allocation.
Custom attribute names and namespaced tangent declarations also share their immutable text when
the operation preserves those declarations. Their length adds no copy work to a normal-only edit.
Position/Normal/Tangent declarations form a bounded spatial block; the remaining sorted
declarations have their own immutable owner. Normal/Tangent edits with unchanged topology share
that remaining block once, so unrelated custom fields do not add descriptor reconstruction work
or edit storage. Iteration and IDs still use the complete canonical local order. Actual
Corner/Face projection and metadata-owner changes retain their required traversal and storage.
New or remapped indices still qualify each value against their primitive-local vertex domain.
The private constructor builds generated/projected fields at their original width and directly
retains unchanged complete fields. A compact new directory holds these actual children, without
retaining its old geometry root or superseded Normal/Tangent buffers. The Selected constructor owns changed geometry,
profile and morph dependencies and shares unchanged domains. Read-only discovery can inspect
strictly ascending target IDs without selection storage; changed explicit selections retain their
actual sorting/mapping storage. Every explicit target lookup runs in caller order before duplicate
or topology checks. Explicit point/line targets retain their unsupported-topology rejection;
work evidence includes the actual discovery and inspection passes.
Preparation owns the complete observed selection count. Only changed replacements enter the
Core transaction; unchanged targets need no copied ID directory or complete edit rows. The report
still resolves any surviving input primitive in the accepted generation, including unchanged ones.
Control-cost credits are separate from consumed actions. Duplicate/stale targets, unsupported
dependencies, a later target's numerical failure or cancellation return the original immutable Scene.
Consumed work never exceeds the supplied cap. Attempted-work evidence also retains the final
denied envelope, so a rejected request may report a larger attempted count without executing it.

`NormalOrientation::StoredOrder` uses the exact retained triangle tuple.
`SceneFrontFace { assume_unknown }` follows declared winding, requiring an explicit assumption
when that fact is unknown and a new Normal is needed. This operation retains index order and
SceneSpace. To reflect or change whole-Scene winding, first lower any polygons/strips/fans that
need it, then call `convert_scene_space`; that conversion transports the generated fields and
Corner tuples together.

Match the nongeneric report's `outcome()` explicitly: `PostProcessOutcome::Unchanged` has no
effects, `Geometry(GeometryPreparationReport)` owns geometry evidence, and
`SpaceConversion(SpaceConversionReport)` owns conversion declarations and effects. Common
`operation()`, `resources()`, input/output generations, `disposition()` and `matches_scene()` remain
on `PostProcessReport`. The request's operation kind does not determine which fields changed.

In a `Geometry` outcome, `selected_target_count()` gives the evaluated selection size.
`field_effects()` counts actual writes, replacements and removals. Preserving a Normal
while generating a Tangent records one Tangent write and zero Normal writes.
`removed_metadata_entries()` counts removals across the operation. Call
`geometry.resolve_primitive(&scene, input_id)` to read the surviving primitive and its
fields in the accepted generation. The lookup checks both generations and also works for
unchanged primitives outside the selection. Use the updated field's own `id()` for further
lookups.

`geometry.remaps()` lends a `TriangulationRemap<'_>` for each actual topology lowering.
`corner_origin()` maps an output Corner to its source; `corner_images()` enumerates all output
occurrences of a source Corner. `face_range()` and `face_origin()` use source Face prefix offsets,
including empty output ranges. These queries check the endpoint's generation, primitive owner
and range, returning `ForeignOwner` or `OutOfRange` as appropriate. The origin and offset slices
borrow the owning report, not the temporary remap view. They remain usable after either Scene
is dropped while that report lives. Direct triangulation preserves authored fields and scalar
precision; combined preparation reports source-field preservation from actual replacement and
removal. Adding a previously absent field preserves existing source values. Vertex identity/order
remains preserved.

An entirely unchanged request retains the original generation and input IDs. Any returned error
preserves the caller's original Scene; typed error causes and source chains own their evidence
independently of source/runtime lifetime. Single-target triangulation/Normal/Tangent functions
use the same transaction and the same geometry evidence owner.

## Application list buffers

Use `baozi::postprocess::list_vertices(primitive)` to explicitly obtain list draw tuples from
Points, LineList, LineStrip, LineLoop, TriangleList, TriangleStrip or TriangleFan. It returns
`Result<ListVertices<'scene>, VertexLayoutError>`. The borrowed Scene retains its original topology.
Polygons require explicit `triangulate_primitive` or selected triangle preparation first.
`triangle_vertices(primitive)` is the strict TriangleList entry and returns the same shared view
and tuple types; it rejects every other topology, even when empty. The former triangle-only public
type names are replaced by `ListVertices` and `ListVertex`.

The layout and its tuple views are `Copy` and borrow the current primitive:

| Layout method | Result |
| --- | --- |
| `primitive()` | The original borrowed `PrimitiveRef`, with source topology |
| `topology()` | Output Points, LineList or TriangleList |
| `len()`, `is_empty()` | Expanded application tuple count and emptiness |
| `vertex(index: usize)` | `Option<ListVertex>` with an out-of-range check |
| `vertices()` | An independent exact-size, double-ended, cloneable iterator |
| `indices()` | Allocation-free `Range<u32>` from zero to output tuple count |
| `attribute(semantic, domain)` | One selected `Option<ListAttribute<'scene>>`, bound once |
| `attributes()` | Lazy, retained-order, exact-size and double-ended bound field streams |

Points and native lists retain their Corner order. For source Face `f` and source Corner count `n`,
assembly uses these exact Corner ordinals before resolving source indices:

| Source topology | Output topology | Source Corners per output element |
| --- | --- | --- |
| Points | Points | `[f]` |
| LineList | LineList | `[2f, 2f + 1]` |
| LineStrip | LineList | `[f, f + 1]` |
| LineLoop | LineList | `[f, (f + 1) % n]` |
| TriangleList | TriangleList | `[3f, 3f + 1, 3f + 2]` |
| TriangleStrip | TriangleList | even `f`: `[f, f + 1, f + 2]`; odd `f`: `[f, f + 2, f + 1]` |
| TriangleFan | TriangleList | `[f + 1, f + 2, 0]` |

Every output element follows source Face `f`. Degenerate elements remain present and occupy their
original Face, including strip parity and the closing loop edge. A two-Corner loop yields both
directions. Core-authored strips/fans/loops without a complete element yield zero tuples; their
source Vertex/Corner data remains in the Scene. glTF's format-specific minimum counts are stricter.
Checked expansion returns `VertexLayoutError::SizeOverflow` when the output count cannot fit u32.

`vertex.index()` is the expanded application ordinal. `source_corner()` gives the original Corner;
`source_vertex()` resolves that Corner through source indices or implicit indexing; `source_face()`
is the assembled source element. These are independent ordinals: a fan hub has the same source
Corner/Vertex in several Faces. Endpoints use the current generation-qualified `PrimitiveId`.
Earlier edit reports own any relation to a prior Scene. Vertex fields follow the source Vertex,
Corner fields follow the source Corner and Face fields follow the source Face.

Equal tuples may repeat. No deduplication, welding, precision conversion, normal generation,
coordinate conversion or numerical degeneracy test occurs in these readers. Unreferenced source
vertices remain in the Scene and are not appended to the draw layout.

`vertex.attributes()` iterates all primitive fields in retained order. For each `VertexAttribute`,
`field.attribute()` returns the original `AttributeRef`, including semantic, source domain, and
dense/sparse representation, while `field.element()` returns the selected borrowed `AttributeElement`.
`vertex.attribute(semantic, domain)` selects one complete key in O(attribute count). Vertex and
Corner normals or UVs with the same semantic remain separate; Face/custom fields are available
without shadowing another domain. Full-field iteration visits each descriptor once per tuple
instead of repeating keyed searches. No input-sized field inventory is allocated.

For a selected field across a complete draw, bind `layout.attribute(semantic, domain)` once.
Its `ListAttribute::element(&self, draw_index)` maps the draw ordinal to the original Vertex,
Corner or Face and calls the same core element reader. `elements(self)` owns the borrowed view
and returns an exact-size, double-ended, cloneable iterator of `AttributeElement<'scene>`.
This keeps descriptor lookup outside the per-tuple loop without a payload cache or allocation.
For example, select `Position` in `AttributeDomain::Vertex` once, then visit
`positions.elements()` while performing the application's chosen scalar conversion/copy.

The bound stream's `len()` counts draw occurrences; `attribute().len()` counts logical elements
in its original source domain. A present field on an empty draw remains `Some`; a missing key is
`None`. Out-of-range draw indices, including `usize::MAX`, return `None` before sparse-default
selection. Explicit/default slice identity, repeated indices, seams and all scalar bits are
preserved in both forward and backward reads. `attribute()` exposes the original descriptor,
and `layout()` retains its owning primitive. Streams and elements may outlive temporary layout
wrappers while remaining tied to the original Scene.

`vertex.influences()` borrows the complete row at `source_vertex().index`, preserving absence, empty
rows, every influence, weights, and source order. `vertex.morph_delta(target_id, semantic)` returns
`Result<Option<Vec3>, SceneLookupError>` after resolving the target through the current primitive.
A wrong generation or logical-mesh owner is an error. A missing semantic stream is `None`; an
implicit zero in a present sparse stream is `Some(Vec3::ZERO)`. All repeated tuples of one source
Vertex use that same Vertex for both base data and deformation. Skin palettes and effective morph
weights still come from the mesh instance, so sharing a layout does not select one instance's skin
or override vector. The original morph target/delta readers remain available for source presence
and representation.

A Scene with no authored deformation returns empty mesh default weights, absent primitive
influences and absent instance skin/weight overrides. Those logical rows follow the actual
geometry without allocating per-row defaults. An explicitly present empty influence group or
instance override still retains its presence. Snapshot traversal includes every logical default
row and produces the same semantic content as equivalent explicit defaults.

Constructing and reading this layout allocates no heap storage, changes no Scene, and starts no
operation invocation or account/resource report. Tuple element slices borrow the Scene, so they
can outlive a temporary layout/iterator but cannot outlive that Scene. Application-owned buffers
copied from them have their own lifetime.

Allocate and size the application's concrete vertex/SoA buffers explicitly. A nonindexed draw can
consume the tuples directly; an indexed consumer may collect `layout.indices()` into its own
buffer. Buffer allocation, checked size products, fallible reservation, packing, field selection,
and interruption of the extraction loop belong to application code and are outside library
accounting. Repeated Corner data can produce larger buffers than a deduplicated layout; zero reader
allocations do not imply small application buffers. The helper does not truncate influences,
reduce precision, or authorize such losses.

### Authored and effective material assignments

`primitive.material_assignment()` returns one typed value: `MaterialAssignment::Unspecified`,
`Authored(material)` or `ImplicitDefault(material)`. The material view has the same Scene lifetime
and generation as the primitive. `authored_material()` returns a material only for an authored
binding; `effective_material()` returns either authored or implicit shading data. These helpers
derive from the same assignment and allocate nothing. An unspecified assignment supplies no
format-independent fallback material.

The glTF profile creates one shared generated default PBR material when selected primitives omit
their material binding. An authored empty material remains authored even when its factors match
that default. Source-scope counts describe authored material objects; canonical material inventory
also includes generated defaults. Applications can select effective shading and inspect authored
presence without inferring a format from IDs or paths.

## Hierarchy and spatial declarations

`nodes()` visits authored nodes in local order and `node_count()` gives their number. `roots()`
visits the ordered authored roots. Every node has independently iterable ordered `children()`
and a source-preserving `authored_transform()`. `local_matrix()` derives a matrix from the
authored Matrix or TRS when the application needs one.
TRS reads preserve raw quaternion components. Matrix derivation normalizes a temporary
effective rotation in F64; nonzero quaternion amplitude does not become scale or shear.
The same interpretation applies to base-pose world queries and detached animation evaluation.

`scene.relations(RelationsQueryLimits::new(max_work, max_bytes), cancellation)` builds an opt-in
owned `SceneRelations` index. `relations.parent(node_id)` returns the optional parent ID;
`relations.instances(node_id)` returns an allocation-free exact-size iterator over that node's
mesh-instance IDs in Scene inventory order. Roots have no parent, and a node without a placement
has an empty instance row. Both lookups check generation before range.

Construction takes O(nodes + edges + instances) work and admits its parent, CSR-offset, instance
ordinal and temporary cursor capacities before allocation. Query limits and optional cancellation
are independent of import accounting. `allocated_bytes()` reports actual retained table capacity;
construction byte limits include temporary cursor storage. The index owns no Scene or resource
payload and remains readable after Scene teardown. Derive a new index for any edited generation.

### Base-pose world transforms and static bounds

`scene.base_pose_world_transforms(limits, cancellation)` derives an owned
`BasePoseWorldTransforms` table in one linear forest traversal. Use
`SpatialQueryLimits::new(max_work, max_bytes)` and optionally borrow a `CancellationToken`.
The table preserves the originating generation and may outlive the Scene. Its
`node_transform(NodeId)` checks generation/range and returns a column-major
`[[f64; 4]; 4]` local-to-world matrix in O(1).
Every ancestor contributes `parent_world * local`, including nodes without attached geometry.
Coordinates, units and unknown declarations remain those of the Scene.

For a single placement, `node.base_pose_world_transform(limits, cancellation)` evaluates
only that node and its ancestors in the same order as the full table. `node.parent()` exposes
the authored parent and returns `None` at a root. The scoped query charges one work unit per
node on the path, including the requested node, and checks the actual capacity of its temporary
path. A root query uses no heap storage.

`scene.visit_base_pose_placements(limits, cancellation, |instance, world| ...)` visits mesh
instances in publication order. It evaluates their ancestor paths under one query budget and
reuses shared ancestor matrices. Two recent placement matrices are cached inline, so repeated
visits alternating between two leaves can reuse both results. A leaf outside those two entries
composes its transform from the cached ancestors. Empty and all-root visits use no heap storage.
The callback can observe a prefix if the query fails or is cancelled.

The named pose is the authored node base pose. Clips may be present, but these queries do not
sample a time or interpolate animation. Node transforms are available even for nodes participating
in skinning or morph animation. Query a placement with
`world.instance_bounds(instance, limits, cancellation)` or explicitly aggregate all placements with
`world.scene_bounds(scene, limits, cancellation)`. The latter rejects a different Scene generation,
including an empty Scene from another publication. Recompute the table after a successful edit.

Bounds enclose all logical Vertex Position elements for each placement, including unreferenced
vertices and sparse defaults. They do not depend on topology or index-stream emptiness. This set
can be larger than the draw tuples described above. An uninstanced mesh does not contribute to
Scene bounds. Actual positions are transformed rather than corners of a local box, so rotation
and shear do not introduce nonexistent vertices. No geometry is flattened or baked.

An instance with a skin or any nonzero effective morph weight returns a typed error identifying
that instance. A present instance override replaces mesh defaults; `-0.0` counts as zero. Morph
definitions/deltas and inert influences without an instance skin remain readable and do not
prevent a query. Other static instances can be queried individually. Whole-Scene aggregation
fails on any unsupported placement, without publishing a partial bound. No contributing vertices
returns `None`; an actual point returns `Some` with equal minimum and maximum.

Authored `Mat4` and TRS components retain their F32 contract. Query derivation widens those
components and composes local/world matrices in F64 without a per-node F32 projection. Dense
and sparse Position elements of either width enter F64 point arithmetic directly. Point dot
products add terms in column order and retain their addition residuals through the translation
term. Intermediate or final nonfinite F64 results and nonzero products underflowing to zero
are errors during hierarchical composition and Position transformation. Closed finite F32 authored
components derive finite local F64 matrices
through the fixed TRS expression, without repeating a finite-output scan. `Aabb::min` and `max` are
`[f64; 3]` bounds over the computed F64 world vertices. The result has no certified interval guarantee
over exact real arithmetic. Negative, nonuniform and zero scales
need no inverse and are supported.

Final public node indices retain the producer batch order, independent of traversal. A forest
of roots appends each final F64 matrix directly and takes one work unit per node. A single root
lives inline, admits a zero-byte limit and reports zero `allocated_bytes()`. A forest with child
edges also initializes the matrix slots and admits a temporary queue of node indices. For N
source nodes that construction takes 2N work units. The query checks complete work and requested
capacity before allocation, then checks actual capacity before initialization. The byte limit
covers the table and any queue, while `allocated_bytes()` describes the retained table.
Bounds-query work counts visited instances, effective morph weights, primitives and logical
Position elements. The query reads each primitive's Position field directly.
Sparse Position arithmetic transforms each explicit row once and the default once if any logical
row is implicit. Rows are visited in source order, with the default evaluated at the first missing
ordinal; a numeric error therefore identifies that same first failing logical vertex. Empty and
fully explicit sparse fields do not evaluate their unused default. Remaining implicit rows retain
one work unit each, admitted in batches of at most 256 with cancellation checked before every
batch. An exhausted budget reports its first denied unit before reaching any later explicit row
or default evaluation. For one primitive without effective morph weights, logical Position counts
16, 4096, and 65536 require 18, 4098, and 65538 units per placement, even when the only explicit
row is the final vertex.
Bounds queries allocate no heap storage and scan only the requested placement unless the caller
explicitly asks for the complete Scene. Cancellation is polled throughout and before success.
These derived allocations belong to the query, independently of import/postprocess retained-storage
accounting. The canonical Scene, metadata, direct source origins and snapshot do not change.

### Cameras, lights and spatial declarations

Node camera/light attachments follow to scene-owned definitions. `scene.space()` returns the
non-generic `SceneSpaceRef` with handedness, axes, units, winding, and UV origin, preserving unknown
facts. Tangent conventions are read from the actual attribute. Reading never assigns missing units
or performs an implicit coordinate conversion.

Match `camera.projection()` as `CameraProjection::Perspective(parameters)` or
`CameraProjection::Orthographic(parameters)`. Each payload includes its complete `axes()` alongside
FOV/aspect or half-extents and clipping distances. `light.definition()` returns the complete
`LightDefinition`, including kind, axes, canonical tint, and photometric intensity.
The old frame-free kind/tuple and light scalar getters are removed.

`LocalAxes::basis_matrix()` maps the fixed optical reference coordinates (+X right, +Y up,
-Z forward) into the attached node's local coordinates. Apply the node's evaluated placement
after this basis. All three signed axes are independent, so reflected frames remain reflected.
Coordinate conversion composes this intrinsic basis without adding nodes or changing attachments.

## Materials and images

`primitive.effective_material()` follows its effective assignment. A material exposes its authored name, shading
model, alpha behavior, factor groups, and ordered bindings. Legacy diffuse factors retain their own
meaning; they are not reinterpreted as PBR base color by a getter.

A binding describes a material use: texture role, UV set, source-channel mapping, color
interpretation, transform, strength, blend operation, and optional source property key.
`binding.uv_set()` returns a direct `u16` in `0..=65535`; there is no coordinate-source enum or
generated spatial mapping. The index is independent of a primitive's UV stream count. Resolve it
with `primitive.texcoords(u32::from(binding.uv_set()), domain)`, choosing Vertex or Corner explicitly
and handling an absent stream. Reads do not generate coordinates or select another set implicitly.

Follow `binding.texture().image()` to encoded bytes and `texture.sampler()` to sampling state.
Binding, texture, sampler, and image identities remain distinct. Image decoding belongs to the
application. Factor groups and closed binding values are returned by value; names, optional source
keys, and encoded bytes borrow the Scene's actual storage. No getter allocates a replacement model.

`material.factors().emission()` returns the raw RGB `factor()` and independently authored
`strength()`. Absence means an effective multiplier of one; an explicitly authored one remains
`Some(1.0)`. `effective_rgb()` derives their product in F64 without changing either input.
The effective emissive sample additionally applies the active binding's color transfer, texture
sample and binding strength once. It does not participate in glTF Unlit shading.
`clearcoat()`, `transmission()`, `thickness()` and `sheen()` each return an independent optional
typed group. An absent group remains distinct from a present default. Custom authoring assembles
checked leaves through `MaterialFactors::empty().with_*`; there is no supplemental factor bag.

Public authoring takes the same direct UV index as the third argument to
`MaterialBindingAuthoring::try_from_parts`. Convert a wider source index with a checked narrowing
conversion before calling it. Only the optional descriptive source key gives binding authoring its
borrowed lifetime; numeric and closed behavior values are owned.

Whole-Scene space conversion scales present typed thickness and signed displacement strength by the
positive unit ratio. Other factors and optional groups, normal-map strengths, and UV indices and
transforms keep their exact bits. A changed appearance rebuilds its row tables while sharing the
encoded-image and text pools; destination byte slices and text borrow that same retained payload
owner and remain usable when the source Scene is dropped. If no appearance bits change, the row
owner is shared as well. See [appearance ownership and accounting](scene-ir.md#appearance-storage-and-accounting)
for the private storage boundary and its resource limits.

## Identities and iteration

Get typed IDs from views. Scene lookups check generation and collection range. A primitive ID also
qualifies its logical-mesh owner; `mesh.primitive(id)` rejects another mesh's ID. Related views from
the same borrowed Scene follow their already validated links directly.

Iterators are independent, exact-size, and may be stopped, restarted, or interleaved. Payload slices
borrow the Scene itself, so they outlive a temporary view or iterator. Dropping a view performs no
validation transaction and requires no `finish()` call.

## Metadata and source objects

`scene.metadata_entries()` is an independent exact-size, double-ended, cloneable iterator over
borrowed `MetadataEntryRef` values. `metadata_count()` gives its size. `key()` borrows the retained
namespaced key, and `value()` returns a closed `MetadataValueRef`: scalars, strings, byte payloads
with media type, vectors/colors/matrices, or typed dense arrays. Vector and matrix payloads expose
their validated packed scalar slices; array `len()` counts logical values. Reads allocate no heap
storage, parse no JSON, and preserve the stored scalar bits and byte spelling.

`owner()` distinguishes `MetadataOwnerRef::Entity` from `SourceObject`. An entity token includes the
current Scene generation. Compare it with `metadata_owner()` from the Scene or an entity view to
associate entries without constructing canonical numeric coordinates. A token's `descriptor()`
is descriptive; it is not a reusable cross-generation ID. Iteration places entity owners first,
then source-object owners, with each owner's keys in strictly increasing byte order.

Source metadata belongs to the original source object even if that object has no single canonical
entity. A buffer or animation sampler can contribute to many canonical owners, and a document
need not correspond to the selected Scene. Source metadata is not duplicated for those consumers
and survives edits that remove a derived attribute. Entity metadata follows canonical remaps and
is removed when its actual owner is deleted.

`scene.source_identities()` and `profile_resources()` expose the retained source and resource
inventories. `SourceIdentityRef` follows its sanitized `resource()`, format, optional display name,
locator, and optional content digest. A locator may be `Indexed`, `Structural`, or `Namespaced`.
The `Structural` value carries an original ordinal, optional parent ordinal, and a half-open byte
range in that resource. The ordinals are source coordinates. GLB ranges are relative to the start
of the container. `Namespaced` carries a schema, version, and borrowed value.
`ProfileResourceRef::stability()` keeps replay evidence separate
from the resource's identity text; a public identity grants no IO access. Source/resource lookup
uses a segment range search in O(log segment count); getters then borrow the resolved rows.
Numeric inventory indices are local to a Scene generation and are not persistence keys.
Equality of `SourceIdentityRef` compares its generation and inventory row. Correlate across edits or
imports through the retained resource, format, and locator fields, keeping digest and replay
stability separate.

`source.metadata_entries()` selects just that source object's entries in key byte order. Two binary
searches over the sorted metadata directory cost O(log metadata count); iterating the resulting
range costs O(1) per entry. An object without extras returns an explicit empty iterator. This reader
borrows the same descriptors and payloads as the whole-Scene inventory, without scanning unrelated
entries or copying the source JSON.

For selected glTF extras, match `SourceObject`, then `MetadataValueRef::Bytes` with media type
`application/json`. The payload includes the exact JSON value, even for an authored `null`, scalar,
or empty container. The site key distinguishes direct object extras from nested asset, material,
texture-transform, accessor, animation-target, and camera sites. See the
[glTF profile](../formats/gltf.md#descriptive-source-extras) for the complete key mapping.

All strings and slices borrow the Scene, so they may outlive a temporary entry or iterator but
cannot outlive the Scene. Copy only the application-owned fields needed after Scene destruction.
The [real-asset consumer](../../tools/consumers/assets/README.md) demonstrates that choice for
source JSON, including its resource and versioned locator.

## Direct source origins

Obtain `metadata_owner()` from the current Scene or an entity view. Use
`scene.synthetic_root_metadata_owner()` for the logical root, including an empty forest. The
`EntityMetadataOwner` token qualifies descriptive metadata and an optional
actual declaration origin, even when there are no metadata entries.
`scene.source_origin(owner)` returns
`Result<Option<SourceIdentityRef<'_>>, SourceOriginLookupError>`. Missing
origins are valid, including generated Normal/Tangent fields, implicit
samplers and synthetic roots. A name or numeric source index does not establish
an origin.

The returned source exposes its actual sanitized resource, FormatId, original
locator, optional display name/content digest and exact source-owned metadata.
Source inventories exist independently of canonical entities and their origins.
One declaration can be the direct origin of several owners. This relation is
not an exhaustive contributor list, dependency DAG or operation history.

```rust
use baozi::{EntityMetadataOwner, MetadataValueRef, SourceOriginLookupError, ValidatedScene};

fn print_source_extras(
    scene: &ValidatedScene,
    owner: EntityMetadataOwner,
) -> Result<(), SourceOriginLookupError> {
    if let Some(source) = scene.source_origin(owner)? {
        for entry in source.metadata_entries() {
            if let MetadataValueRef::Bytes { media_type: "application/json", payload } = entry.value() {
                println!("{:?} {} {:?}", source.locator(), entry.key(), payload);
            }
        }
    }
    Ok(())
}
```

After an edit, reacquire owner tokens from the replacement Scene. An older or
foreign generation returns `SourceOriginLookupError::GenerationMismatch`, even
when source payload storage is shared. Existing attribute origins follow the
actual owner remapping. Generated replacements have no invented source.
Source-owned metadata can survive deletion of a derived entity, while that
entity's metadata is removed. Original resource, locator and digest facts permit
cross-generation correlation without making dense IDs persistent.

Attribute origin lookup reads its actual descriptor; other domains use their
supplied sparse origin rows. Neither allocates a bucket for every canonical
owner. Returned strings and bytes borrow their
existing retained owner. Actual target/Corner/Face correspondence and semantic
losses remain in their edit/import reports. The
[public facade tests](../../crates/baozi/tests/source_origins.rs) exercise direct
origins, exact extras, generation rejection and actual edits through this same
interface.

## Deformation and animation

`scene.skins()` exposes ordered joint palettes, inverse-bind matrices, and explicit matrix-space
contracts. A mesh instance follows its optional skin; joint indices in `primitive.influences()`
address that skin's palette. Influence rows preserve empty rows, source order, and parallel joint,
weight, and source-order slices. Reading does not normalize, sort, or truncate weights.

Logical morph definitions belong to a mesh. Primitive morph targets expose dense or sparse deltas
without expanding them, and instances retain their authored weights. Names and optional payloads
preserve the distinction between absence and authored emptiness. `MorphDeltaSemantic::Tangent`
retains VEC3 delta semantics independently of the base Tangent attribute's construction and
handedness declarations; a morph delta does not own or override those conventions.

`scene.animation_clips()` exposes borrowed names, typed targets, key times, values, and tangents.
See [reading retained animation](reading-animation.md) for time domains and interpolation. These
readers expose retained data. The application-owned CPU reference linked there demonstrates
curve, morph and skin evaluation without adding a playback engine to the Scene model.

The [independent consumer](../../tools/consumers/scene) exercises actual public geometry and hierarchy
values outside workspace feature unification. Its fixed feature cases run with
`python scripts/check_features.py`; `--check` records compile evidence only.
