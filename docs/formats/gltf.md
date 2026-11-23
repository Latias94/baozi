# Selected glTF 2.0 / GLB Profile

## Summary

- Format: glTF 2.0 / GLB
- Crate: `baozi-format-gltf`
- Admission: source builds, for the exact profile below
- Public facade feature: `format-gltf` (also included in `all-formats`)
- Parser: private Baozi selected-profile document with metered tables and borrowed source ranges
- Extensions: `.gltf`, `.glb`
- Media types: `model/gltf+json`, `model/gltf-binary`
- Encoding: JSON plus binary buffers, base64 buffer data URIs, or GLB container
- Sidecar policy: selected external buffers and images through the origin-qualified `ParseContext`
  dependency resolver; base64 buffer data URIs and GLB BIN payloads remain embedded in the
  enclosing primary resource

## Current Status

`baozi-format-gltf` imports the selected-scene PBR/unlit, skin, morph, and TRS animation profile below.
Enable `baozi/format-gltf` to register it through `Importer::new()`, or register `GltfImporter`
in a custom registry. The curated default format set remains OBJ/MTL and STL.

The private document borrows admitted JSON/BIN and unescaped strings, owns metered typed tables,
and admits escaped-string storage before decoding. Accessor reads use checked immutable buffer
layouts. Document/index owners are destroyed after normalization and before canonical submission;
no owning generic JSON tree or opaque allocation multiplier participates in production decoding.
The ownership and replacement boundary is defined in
[`ADR 0027`](../adr/0027-gltf-backend-ownership-and-replacement-policy.md).

The crate remains `publish = false` until package/release checks are complete. Source admission
does not assign Beta/Stable maturity or a full glTF conformance claim.

The previous decoder's `gltf_import` fuzz target executed the six known malformed JSON/GLB reproducers and
a bounded 256-run Linux ASan campaign on the immutable `2dc2fc8` source archive. The maintained
validator corrections reject the demonstrated out-of-range POSITION reference and missing camera
projection payload without a panic fallback. That integration also passed the complete workspace
suite, normalized/source-mapping regressions, and independent debug/release typed consumers on
ordinary Windows main stacks. Exact execution scope is recorded in
the [delivery progress](../reviews/2026-10-29-delivery-progress.md). The short campaign establishes
baseline malformed-input safety for that source state; it does not qualify the replacement
document. Fresh target/sanitizer and archive-consumer evidence belongs to the
[maturation execution record](../reviews/2026-11-02-first-release-maturation.md).

Content detection recognizes the GLB magic or the root JSON object's `asset.version`
member for glTF 2.x within the configured probe. Metadata strings and nested objects cannot
supply that version evidence. An incomplete signature can still reach parsing through a file
extension or forced selection, according to the common selection policy.

## Supported Profile

- All seven authored primitive modes: POINTS, LINES, LINE_LOOP, LINE_STRIP, TRIANGLES,
  TRIANGLE_STRIP and TRIANGLE_FAN. Canonical topology, primitive order and absent versus present
  indices are preserved. Import performs no mode expansion or primitive discard. Consumers may
  explicitly use [`list_vertices`](../model/reading-scenes.md#application-list-buffers) for borrowed
  Points/LineList/TriangleList draw tuples.
- Positions, normals, tangents, texture coordinates, colors, indices, and complete paired
  `JOINTS_n` / `WEIGHTS_n` streams when present. Influence set indices start at zero without gaps;
  the existing attribute, cell, work and storage limits bound their count.
- Application-defined vertex attributes retain their exact `_SOURCE` semantic under the `gltf`
  namespace. SCALAR and VEC2/VEC3/VEC4 fields preserve F32 values or unnormalized U8/U16 integers
  as canonical U32. Normalized U8/U16 fields decode to F32 using the common normalization rule.
  Dense, sparse and implicit-zero custom accessors use the selected resource closure and
  direct accessor origins of the built-in attributes.
- Contiguous `TEXCOORD_n` and `COLOR_n` sets have no fixed eight-set limit. Actual descriptors,
  logical cells, work and storage bounds determine admission; large set numbers do not create
  max-index-sized tables. Indexed spelling and continuity rules are detailed below.
- Selected FLOAT base NORMAL and TANGENT.xyz use the pinned Khronos Validator's absolute
  Vec3 length tolerance `0.00674`, evaluated from decoded F32 components in F64. Length arithmetic
  follows that tool's square-root comparison. This is a compatibility policy, not a
  normative glTF epsilon. Invalid directions return `InvalidAccessor`; admitted values
  retain their authored bits. Existing finite-value and TANGENT.w checks precede the length
  check. It runs in the existing sample traversal after sparse replacement. Quantized directions
  retain their separate decoded-magnitude policy, and morph directions are signed displacements
  rather than unit vectors. Import preserves a missing normal stream; format-faithful flat
  shading is a separate consumer policy.
- Dense and sparse accessors for every admitted accessor use, including geometry, indices,
  influences, morph deltas, animation inputs/outputs and inverse bind matrices. Sparse accessors
  accept an optional base bufferView or implicit zero source components and apply replacements
  before normalized integer conversion. Logical admission accounts for the full accessor count.
- Accessors with neither a buffer view nor a sparse descriptor read as implicit zeros without
  allocating a source zero buffer. Positive logical counts and semantic constraints still apply;
  zero normals, tangents or rotation keys do not become valid through this storage form. An
  authored `byteOffset` requires a view. Pure implicit-zero descriptors retain the specification's
  min/max exception and morph streams keep their logical count with no stored rows. Stored
  dense or sparse morph positions retain actual-data bounds validation.
- Known schema fields distinguish absence from authored `null`. Null is rejected where another
  type is required, including in structurally checked omitted objects; `extras: null` remains
  exact descriptive JSON. Unsigned integer fields accept mathematically integral JSON decimal
  and exponent spellings without an F64 intermediate. Fractional or negative nonzero values and
  values outside the U64/reference/host domains fail explicitly.
- Normalized I8/U8/I16/U16 reads use the nearest, ties-to-even F32 value of the exact rational,
  with signed minima clamped before division. Accessor and influence reads share this rule;
  source influence rows are not renormalized. This stronger Baozi rule can differ by one ULP
  from a reference implementation without establishing a Khronos conformance defect there.
- `KHR_mesh_quantization` admits additional base POSITION I8/U8/I16/U16, signed normalized
  NORMAL/TANGENT, and signed or unnormalized unsigned TEXCOORD encodings. POSITION may be
  normalized or unnormalized. Morph POSITION admits signed I8/I16 with either normalization;
  morph NORMAL/TANGENT admit signed normalized I8/I16. All existing FLOAT encodings remain.
  COLOR, JOINTS and WEIGHTS keep their core component profile; application-defined attributes use
  their separate scalar profile below without requiring quantization. Both `extensionsUsed` and
  `extensionsRequired` must declare quantization, even for a recognized extra encoding in an
  omitted mesh. A used-only declaration is invalid even when all attributes happen to be FLOAT.
  Canonical values remain F32; source integer widths do not reduce logical admission or change
  node/skin/UV transform semantics. Quantized directions retain their decoded magnitudes.
  Selected UV/color morphs remain outside the admitted morph profile.
- Mesh bounds describe stored components, including normalized integer endpoints. Integer
  bounds must be integral and in the source component range before any F32 conversion. Optional
  bounds on supported streams, including JOINTS/WEIGHTS, are checked in their existing single
  materialization traversal after sparse replacement. POSITION bounds are required; pure implicit
  zero descriptors keep the exception above. No second full buffer pass or dequantization bake
  is introduced.
- Node hierarchy, node transforms, mesh binding, node-level skin binding, and camera binding.
- Every declared node observes matrix/TRS mutual exclusion, even for an authored identity matrix
  or omitted node. Matrix-authored transforms require an exact affine bottom row, nonzero spatial
  columns and the frozen orthogonality tolerance in ADR 0027. Reflections and nonzero subnormal
  scales retain source bits. Explicit zero TRS scales and inverse-bind matrices have their separate
  contracts; the node-matrix test does not tighten them.
- Frozen format-owned scene selection through `GltfImportOptions`: `DocumentDefault` uses a
  declared default, otherwise a sole scene or a validated parentless-node projection when no
  scenes are declared. Multiple declared scenes without a default require an explicit
  `GltfSceneSelection::SceneIndex`; no declaration-order fallback is applied.
- Skins with joint node references, optional skeleton root, and optional inverse bind matrices.
  An inverse-bind accessor must contain at least as many matrices as the skin has joints. The
  importer retains only that joint-associated prefix; extra trailing matrices do not create
  joints or canonical matrix rows. Accessor schema and complete source ranges remain checked.
  The retained prefix must contain finite affine matrices; an absent accessor supplies identities.
- VEC3 POSITION/NORMAL/TANGENT morph deltas in the FLOAT or quantization encodings above, with
  equal target width across morph-bearing primitives, zero deltas for empty targets or primitives
  without targets, zero mesh defaults when weights are absent, and complete node weight overrides.
  Delta streams require the corresponding base semantic. An implicit-zero accessor with sparse
  replacements retains its selectors and decoded XYZ tuples in Core, including explicit zero
  tuples and FLOAT signed zeros. Unlisted vertices read as zero. An accessor with a base bufferView
  produces a dense delta stream. An implicit-zero accessor decodes only explicit rows and includes
  zero in its bounds if any logical row remains implicit. The full logical count contributes to
  the morph-cell limit. Decoding work and live bytes follow the physical values and selectors.
  Unsupported morph semantics are rejected explicitly.
- Perspective and orthographic camera projection data. The canonical projection retains the
  decoded F64 parameters. Orthographic `znear` accepts positive values and canonicalizes
  an authored zero to positive zero.
  [Khronos orthographic camera schema](https://github.com/KhronosGroup/glTF/blob/8e798b02d254cea97659a333cfcb20875b62bdd4/specification/2.0/schema/camera.orthographic.schema.json)
- Typed `KHR_lights_punctual` directional, point and spot definitions, selected by node
  attachments. Shared definitions retain their source ordinals, names, exact extras and direct declaration
  origins; unreferenced definitions remain omitted. Light-only scenes need no geometry or
  sidecar IO. The existing checked core photometry and spatial conversion remain authoritative.
- Selected `extras` values, including document/asset, scene, buffer/view/accessor, animation sampler,
  and nested schema sites, retained as exact `application/json` bytes under source-object metadata
  owners. Source objects without a canonical entity keep their own identity and metadata.
- PBR metallic-roughness retains `baseColorFactor` as linear F32 RGB and F64 alpha. The alpha
  remains in the closed unit interval and survives Scene reads, snapshots and detached output.
- Alpha masks retain their finite, nonnegative `alphaCutoff` in F64. Coverage is inclusive.
  A base alpha of `0.7` passes cutoff `0.7` when vertex and texture alpha are both one.
  Cutoffs `1.00000001` and `1.5` discard all fragments. A renderer can use the retained base
  alpha and cutoff to derive a comparison threshold for the vertex and texture alpha product.
  [Khronos alpha coverage](https://github.com/KhronosGroup/glTF/blob/8e798b02d254cea97659a333cfcb20875b62bdd4/specification/2.0/Specification.adoc#alpha-coverage)
- Typed `KHR_materials_emissive_strength`: raw emission RGB and independently authored strength
  survive reads, snapshots, conversion and owned application output. An absent extension retains
  `None`; an empty object retains explicit default strength one. Effective emission is derived in
  F64. Selected invalid, negative, overflowing or nonzero-underflowing strength and the forbidden
  Unlit combination reject before dependency IO; image bytes and binding strength are unchanged.
- Typed `KHR_materials_unlit` materials through the existing `ShadingModel::Unlit`, with base color,
  vertex colors, alpha coverage and double-sided state. Original PBR fallback factors, bindings and
  their resources remain retained independently of the active shading model.
- Typed `KHR_materials_clearcoat` and `KHR_materials_sheen` groups retain authored absence versus
  an explicit empty/default group. Their source unit-range factors are checked before narrowing;
  zero factors do not remove authored bindings or resources. Both extensions exclude Unlit;
  specular-glossiness remains outside this producer profile.
- Clearcoat intensity samples red as data, coat roughness green as data, and the independent
  coat normal RGB as data with its finite signed scale. Sheen color samples RGB as sRGB color;
  sheen roughness samples alpha as data. Each slot retains its own UV selection, texture transform,
  exact nested extras, texture/image/sampler identity and direct declaration origins. Binding order is the existing
  five core slots followed by coat, coat roughness, coat normal, sheen color and sheen roughness.
  A clearcoat normal binding requires authored NORMAL and TANGENT attributes or a base normal
  texture, as the extension specifies. Import does not silently generate the missing frame.
- Base color, metallic-roughness, normal, occlusion, and emissive texture URI references.
  Texture `source` is optional in the document. Unselected source-less textures remain
  omitted; selected textures without a supported image provider return `UnsupportedFeature`
  with subject `texture-source`. Present out-of-range image references remain document errors.
- The typed `KHR_texture_transform` slice for selected base color, metallic-roughness, normal,
  occlusion, emissive, clearcoat and sheen texture bindings, including the extension `texCoord` override. Its
  finite transform and canonical UV-set bounds are checked before dependency I/O, and the values
  participate in the canonical material-binding snapshot.
- Y-up, right-handed, +Z asset front, meters scene space metadata, counter-clockwise fronts, and
  upper-left UV origin.
- Each imported base `TANGENT` attribute owns `TangentConventions` with an unknown construction
  algorithm and `SignInW` handedness encoding. Read these facts through that attribute's
  `tangent_conventions()`, independently of its primitive's other streams and the Scene's spatial
  declarations. An absent base tangent has no convention declaration. Morph `TANGENT` deltas
  retain their separate VEC3 delta semantics; importing authored tangents does not claim MikkTSpace
  generation.
- Node translation, rotation, and scale animation with source clip/channel identity, duration, time
  domain, interpolation, retained channel order, and non-contiguous source indexes preserved through
  canonical storage. Whole clips outside the selected scene are scope omissions; mixed-target clips
  require explicit `SourceSemanticLoss` authority before outside channels may be filtered.
  Each selected clip name must fit `max_string_bytes` in UTF-8 before its buffers are opened.
  Timestamp accessors read for a retained clip, including those used only to compute its duration,
  must declare scalar `min` and `max` bounds. Baozi checks the declarations before opening
  buffers. For data-backed accessors it compares the F32 bounds to the first and last decoded
  timestamps after sparse substitution.
  Channel source indices are local to each source clip, retain gaps after filtering and may
  repeat across clips. Canonical channel rows and metadata owners remain globally distinct.
  Channels with the same input and output accessors, interpolation, target kind, and value
  width share one decoded curve across the selected clips. Curves using the same input
  accessor share one time track. Channel targets, sampler origins, and clip metadata remain
  distinct. The animation cell limit counts the source bindings before decoding.
  Rotation source values use the pinned Validator's absolute length tolerance `0.00769`.
  Static JSON component bounds are checked before F32 narrowing; length uses materialized
  F32 components in F64, matching the official executable. Binary animation tuples use the
  same length arithmetic. This adapter-owned source policy is separate from Core's
  finite nonzero authored-rotation invariant. Accepted source bits remain unchanged. Static TRS
  and temporary application evaluation derive effective normalized rotations without rewriting
  keys or cubic derivatives. The earlier [quaternion adjudication](../research/2026-11-02-quaternion-compatibility.md)
  records the superseded strict global policy and its original SimpleSkin rejection.
- A core animation channel without `target.node` contributes no runtime channel, duration or
  channel-only resource closure. Its structure, present references and extension mechanisms remain
  checked, and later retained channels preserve their original source ordinals. For
  `KHR_animation_pointer`, Baozi checks the target shape, extension declaration, and core
  references. A required declaration that passes these checks returns `UnsupportedFeature`
  with subject `required-extension`. Optional pointer channels follow the core ignore rule and
  the declaration emits the existing uninterpreted-extension diagnostic.
  [Khronos animation pointer rules](https://github.com/KhronosGroup/glTF/blob/8846b1aa225dd8430322c03150919df47e3122ae/extensions/2.0/Khronos/KHR_animation_pointer/README.md#extension-usage)
- Morph-weight animation targets the mesh instance attached to the authored source node, even when
  several nodes share a logical mesh. Step, Linear, and CubicSpline retain key-major weight vectors;
  cubic input/value/output parts each contain a complete target-width vector. Output is SCALAR F32
  or normalized I8/U8/I16/U16. Non-normalized integers, U32, invalid counts, non-finite weights,
  duplicate targets, and weights on a node without morph targets are rejected.
- A bounded development `SourceScopeRecord` covering declared scenes, selected/omitted nodes,
  meshes/primitives, materials, textures/images/samplers, skins, accessors/buffer views/buffers,
  animations, animation channels, cameras and light definitions. The selected core resource closure is compiled before
  dependency IO; omitted external buffers/images are not authorized, and selected data-URI or
  buffer-view images are materialized as encoded payloads.
- Typed source-scope selection evidence retains the requested mode and actual source scene or
  parentless projection, plus exact selected/omitted counts. Synthetic roots do not
  manufacture a declaration origin or an operation digest.
- The canonical source profile starts with the document, followed by indexed Buffer and Image
  locators in declaration order within each kind. Each selected external declaration keeps its
  own indexed locator and its structural row in the document. Declarations backed by the same
  acquired snapshot share a resource identity. Geometry, attributes, skins and animation owners
  retain direct declaration origins. Accessor reads borrow the declared prefix of external buffer
  snapshots. The resource observation report hashes and measures the complete acquired dependency,
  including any unconsumed tail bytes.
- The canonical profile conservatively classifies these dependency identities as session-opaque.
  Registered resolver stability remains authoritative in the resource observation report until the
  import/core boundary provides a sealed stable-evidence bridge; format code must not forge that
  evidence from URI strings.
- Development resource-limit coverage for primary assets, decoded JSON text surfaces, external
  buffers, base64 buffer data URIs, GLB BIN payloads, diagnostics, and cooperative cancellation.
- GLB admission retains borrowed JSON and BIN views over the primary snapshot. The JSON view feeds
  the metered structural index and typed document. The selected BIN-backed buffer borrows only
  its declared prefix through accessor materialization. Physical padding is not addressable
  through that view. BIN size does not expand document storage.
- Global `extensionsUsed` and `extensionsRequired` declarations are checked after JSON-root decode
  and before selected closure interpretation. Empty or duplicate names and a required name missing from
  `extensionsUsed` are invalid; unsupported required extensions return typed format failure, while
  unsupported optional declarations without retained payloads emit
  `gltf.extension_uninterpreted_declaration` after selected-payload validation. Unsupported retained
  payloads fail explicitly; a loss opt-in alone does not define a fallback mapping.
  Duplicate detection uses metered name storage and bounded `WorkUnits` sorting.
- Gates cover GLB import, snapshots, malformed external buffers/data URIs, skin validation,
  text preflight, bounded format failures, and the Linux sanitizer-run glTF fuzz target.

### Selecting one declared scene

Enable the facade's `format-gltf` feature. The input type and locator belong to the glTF format;
they use the same option envelopes, preset/caller precedence and immutable import plans as
other format options:

```rust
use baozi::{
    AssetPath, GltfImportOptions, GltfSceneSelection, ImportConfigOverlay, ImportOperationControl,
    ImportReport, ImportRequest, ImportRequestLayer, Importer, OptionCompileLimits,
};

fn import_preview(document: &[u8]) -> Result<ImportReport, Box<dyn std::error::Error>> {
    let importer = Importer::new()?;
    let caller = ImportRequestLayer::new(ImportConfigOverlay::default())
        .try_with_format_option(
            GltfImportOptions::default()
                .with_scene_selection(GltfSceneSelection::SceneIndex(1))
                .to_envelope()?,
        )?;
    let plan = importer.plan(
        &ImportRequest::new().with_caller_layer(caller),
        OptionCompileLimits::default(),
    )?;
    Ok(plan.read_bytes(
        AssetPath::new("preview.gltf")?,
        document,
        ImportOperationControl::default(),
    )?)
}
```

Use `plan.read_asset` with an `AssetIo` namespace when the selected scene needs external buffers or
images. The plan retains its registry and compiled options and can be reused after the creating
importer is dropped. A caller's explicit `DocumentDefault` overrides an explicit preset selection.

`SceneIndex` is a zero-based source index, independent of names and compact canonical IDs. It
selects exactly one declared scene, including an empty scene. Explicit zero for a document with
no scenes is out of range; the parentless-node rule belongs only to `DocumentDefault`. Malformed
option transport fails during request compilation before primary IO. Out-of-range selection
fails with `gltf.invalid_reference`, subject `scene-selection` and the requested index, before
dependency IO or source-scope publication. An ambiguous default fails with
`gltf.scene_selection_required` and the same subject.

The graph preflight checks all declared roots and edges directly on the typed document.
It rejects cycles and multiple parents before selection and enforces the depth limit on the
chosen projection. The chosen roots and descendants determine the resource closure. An omitted resource
cannot pull otherwise unselected nodes into the Scene. A selected skin's joints and skeleton
must already belong to the structural closure. Mixed-target animation retains the existing
`SourceSemanticLoss` requirement. Each projection gets one identity-TRS synthetic root with
selected children in source order, including an empty child list for an empty scene. Import
different projections separately when several source scenes are needed.

`source_scope_record().selection_request()` exposes `DocumentDefault` or
`ExplicitScene { scene_index }`; `selection_outcome()` exposes the resolved source identity.
Both survive a later import failure. Typed selected/omitted counts retain the
actual closure cardinalities, without per-entity strings, transcript hashing or
detail collapse. The synthetic root preserves selected child order and has no
invented source. [ADR 0048](../adr/0048-direct-source-facts-without-derivation-graphs.md)
replaces the former operation/options digest and derivation-graph contract.
The import-options codec remains its separate version-one family.

An omitted primitive may lack `POSITION`. Its authored references still participate in document
validation. A selected primitive without a supported position source returns `UnsupportedFeature`
with subject `primitive-position-source`.

This follows [ADR 0039](../adr/0039-source-document-scene-selection-and-import-closure.md) and
the [pinned Khronos scenes contract](https://github.com/KhronosGroup/glTF/blob/59ecbdba704206bb656965ab4e202881806066f1/specification/2.0/Specification.adoc#scenes).
The deterministic default-selection rules and parentless-node projection are Baozi policies.

### Unlit materials and optional extensions

A selected material's `extensions.KHR_materials_unlit` object selects `ShadingModel::Unlit` through
the existing material contract, normalized row and public `MaterialRef::shading_model()`. The name
must appear in `extensionsUsed`; an optional or required declaration has the same material meaning.
Malformed values and unsupported owner/sites fail before dependency IO. An empty object and admitted
descriptive `extras` are supported; empty nested `extensions` is allowed. Unknown direct properties
and nested extension payloads return `gltf.unsupported_feature` with their original byte ranges.
Khronos permits additional object properties with undefined interpretation; rejecting them is this
selected profile's restriction.

For glTF Unlit, evaluate the retained MR group's base color and `BaseColor` texture together with
vertex color. Alpha mode/cutoff and double-sided state still apply. Read `shading_model()` before
interpreting the complete `factors()` and `bindings()` values. Metallic, roughness, normal, occlusion
and emissive data remain source fallback truth and do not contribute to active unlit evaluation.
Their texture/image/sampler dependencies remain in the retained resource closure and are required
when authored. The importer does not render pixels, rewrite factors or silently discard fallback data.

Unsupported required extensions fail globally. Unsupported payloads on retained owners/sites fail
even with `SourceSemanticLoss` authority; accepting a fallback requires a schema-owned mapping and
appropriate loss evidence. Optional payloads on omitted owners remain scope omissions. An unknown
optional declaration without retained payload produces only the declaration diagnostic above, with
no semantic-loss record. This replaces the earlier misleading `gltf.extension_ignored` diagnostic.

See the [pinned Khronos unlit contract](https://github.com/KhronosGroup/glTF/blob/59ecbdba704206bb656965ab4e202881806066f1/extensions/2.0/Khronos/KHR_materials_unlit/README.md)
and [extension schema](https://github.com/KhronosGroup/glTF/blob/59ecbdba704206bb656965ab4e202881806066f1/extensions/2.0/Khronos/KHR_materials_unlit/schema/material.KHR_materials_unlit.schema.json).

### Camera projection capability

Selected orthographic cameras accept finite, nonzero `xmag` and `ymag`, including negative values.
Canonical magnitudes stay positive; each source sign is preserved in the corresponding intrinsic
`LocalAxes` direction. A negative `xmag` reverses right, a negative `ymag` reverses up, and forward
remains -Z. Node placement stays authored separately. The effective view/projection therefore
retains the source image reflection, including when both magnifications are negative.

The glTF schema requires positive perspective `yfov` and only recommends a value below pi. The
canonical perspective projection supports `(0, pi)`. A selected, otherwise valid camera with
`yfov >= pi`, such as `3.25`, returns `gltf.unsupported_feature` with the typed failure subject
`camera-projection`. Zero orthographic magnification, nonpositive perspective `yfov` or aspect
ratio, and invalid clipping ranges return `gltf.invalid_document` even when the FOV is too wide.
Omitted cameras stay in source-scope evidence.

These distinctions follow the [pinned Khronos camera contract](https://github.com/KhronosGroup/glTF/blob/59ecbdba704206bb656965ab4e202881806066f1/specification/2.0/Specification.adoc#cameras).
Signed image axes use the existing reflection-capable intrinsic frame in
[ADR 0040](../adr/0040-camera-and-light-canonical-semantics.md).

### Punctual lights and spatial consumption

Root `extensions.KHR_lights_punctual.lights` is a definition inventory. Only attachments on
selected nodes select definitions; several nodes may share one light, and a node can also carry
a camera and geometry. Declaration/root-array safety is checked globally, while omitted light
payloads are not interpreted. Selected light preparation precedes dependency IO and uses one
checked `LightDefinition` construction per definition. `max_lights` bounds the number of selected
definitions, counting a shared definition once regardless of its node attachments; omitted
definitions do not consume this limit. Exceeding it fails before dependency IO with the named
`max_lights` resource reason. Public node readers hide the internal synthetic projection root,
as for other glTF scenes.

Directional intensity is illuminance in lux; point/spot intensity is luminous intensity in candela.
glTF linear-sRGB color times intensity is converted through the existing canonical unit-luminance
tint/intensity contract in [ADR 0040](../adr/0040-camera-and-light-canonical-semantics.md).
Defaults are white, intensity one, no range and the standard local frame. Emission points along
local `-Z`. A spot requires a `spot` object; its defaults are inner zero and outer `pi/4`.
Source cones satisfy `0 <= inner < outer <= pi/2` before narrowing and must remain strictly
ordered in canonical F32. Invalid colors/intensities/ranges, authored nulls, overflow and nonzero
underflow reject explicitly. Unsupported selected properties/sites and nested behavior reject
under both loss policies; descriptive extras retain their exact source bytes.

Node scale changes placement through hierarchy composition without scaling range, photometry or
cone angles. Explicit Scene unit conversion scales range and camera clipping/extents, transports
intrinsic axes and keeps emission/cone bits. The detached asset example owns camera/light
definitions, dense node references and the full `SceneSpaceRef` after original Scene/importer/IO
destruction. Its actual renderer is a separate application and qualification boundary.

The [pinned Khronos extension](https://github.com/KhronosGroup/glTF/blob/59ecbdba704206bb656965ab4e202881806066f1/extensions/2.0/Khronos/KHR_lights_punctual/README.md)
defines the source semantics. The finite canonical cutoff policy remains ADR 0040; import does
not promise pixel identity with every other renderer.

### Primitive counts and index validation

Each source mesh retains one logical mesh name across all its primitives.
`max_string_bytes` limits that actual name, and `max_canonical_string_bytes`
counts it once. Import does not construct or limit synthetic per-primitive name
suffixes. Actual selected mesh names remain checked before dependency I/O.
Final text is admitted once by Core. Shared image identities and image/sampler/texture
names retain their own owners; material bindings add their actual source keys and texture
references. Source-string checks and selected predependency lower bounds remain separate
from that final quota. The import session resolves dependency paths. Core charges each
selected resource label at its actual retained size, including generated session labels.

Draw Corner count comes from the index accessor when present, otherwise from the vertex attributes.
glTF requires nonempty points, complete nonempty line/triangle lists, at least two Corners for line
strips/loops and at least three for triangle strips/fans. These format rules are checked before
dependency I/O. Canonical `face_count` and the corresponding import limit/work count assembled
points or segments as well as triangles; stored topology cells count only explicit indices.

Decoded indices must address the Position domain and cannot equal the maximum value of their
original U8/U16/U32 component type. The check runs before source-width information is discarded.
These rules follow the [Khronos mesh contract](https://registry.khronos.org/glTF/specs/2.0/glTF-2.0.html#meshes).
Repeated indices and degenerate elements remain present; import does not perform geometric repair.

### Sparse accessor validation and direct sources

The shared accessor preflight checks the base and both sparse layouts before dependency I/O.
Packed base vertex elements must occupy a multiple of four bytes; aligned short-component
tuples can omit `byteStride`, following the published glTF 2.0.1 alignment rule and Validator.
Distinct vertex accessors sharing one view require an explicit stride. The stride must cover an
element and cannot exceed the view length. Each accessor's view-relative offset is four-byte
aligned; view and accessor offsets independently retain component alignment. These vertex
requirements do not pad tightly packed sparse replacement values or non-vertex streams.
Sparse count must be positive and no greater than the logical accessor count. Sparse index encoding
is U8, U16 or U32; both sparse views must omit `byteStride` and `target`, fit their declared buffers,
and cover all replacements. Relative offsets and view offsets must each align to the corresponding
component size. An accessor without a base view must omit `byteOffset`. Logical decoded size is
checked independently of stored sparse size, and existing semantic count limits still apply.
Base vertex relative offsets and explicit strides also require four-byte alignment. Animation
accessors use tightly packed base views without `byteStride`; integer indices and JOINTS must not
set `normalized`, while supported normalized UV/color/weight/animation values retain their conversion.

After selected buffers are loaded, a single admitted scan of each selected sparse index stream
rejects duplicates, decreasing order and indices outside the accessor count before decoding.
This scan borrows source bytes, charges WorkUnits by the scanned index bytes, and polls between
at-most-4096-index chunks. It creates no auxiliary index table. Source-width primitive restart
checks and semantic value checks then operate on the final accessor values as for dense input.

All declared base, sparse-index and sparse-value references participate in the
actual selected resource closure and preflight, including a completely replaced
base. Selected declaration identities retain their original locators and extras.
They do not retain Source-parent edges after decoding.

Canonical direct origins identify actual declarations: Primitive to Primitive,
Attribute and MorphDelta to their Accessor, Skin to Skin, animation clip/channel
to the corresponding animation declaration, and image to Image. Mesh instances
identify their source Node. Generated/default objects need no invented origin.
`scene.source_origin(owner)` returns that optional declaration; it does not
expose transitive contributing sources or operation history. Source inventories
and source-owned extras remain readable independently of entity origins.

The validation rules follow the
[Khronos sparse accessor contract](https://registry.khronos.org/glTF/specs/2.0/glTF-2.0.html#sparse-accessors).
They add no new component types, extension-provided element sources or matrix forms.

Entity display names retain the complete decoded UTF-8 text, including empty names and embedded
whitespace, under the existing string and storage limits. Scene identities use the source
declaration's ordinal and locator.

### Application-defined vertex attributes

A primitive attribute key beginning with `_` retains its complete decoded JSON spelling. For
example, `_TEMPERATURE` becomes `gltf:_TEMPERATURE`, `_temperature` stays distinct, and
`_Source:raw/µ` retains its punctuation and UTF-8 text. JSON escapes are decoded exactly once;
source field order never becomes an ordinal name. `AttributeSemanticRef::namespace()` returns
`gltf`, and `local_name()` returns the complete original key, including its leading underscore.
The complete `gltf:<source-key>` must fit the core custom-semantic limit of 64 encoded bytes and
contain no control characters. An unrepresentable name fails explicitly; it is never truncated,
sanitized or case-folded.

The admitted payloads are SCALAR, VEC2, VEC3 and VEC4, each with the primitive's complete Position
count:

| Accessor component and normalization | Canonical scalar representation | Retained values |
| --- | --- | --- |
| F32, not normalized | F32 | Exact finite source bits, including signed zero |
| I8 (BYTE) or I16 (SHORT), not normalized | I32 | Exact signed source integers |
| U8 or U16, not normalized | U32 | Exact unsigned source integers |
| I8 (BYTE) or I16 (SHORT), normalized | F32 | Common nearest, ties-to-even SNORM conversion with signed minima clamped to −1 |
| U8 or U16, normalized | F32 | Common nearest, ties-to-even normalized conversion |

The custom-attribute profile supports scalar and vector shapes. U32 vertex components and
F32 accessors with `normalized: true` produce typed accessor errors under the glTF rules.
Custom values retain their authored lane counts and carry opaque application semantics.
Ordinary morph target semantics remain POSITION, NORMAL and TANGENT.

Explicit coordinate or unit conversion preserves these opaque custom values and their exact
types, even for VEC3 fields. Only known spatial semantics receive numeric transforms. The joined
public-facade space-conversion regression checks a real external-buffer glTF through reflection
and unit scaling, including distinct custom names, signed-zero bits and unnormalized integer IDs.

Optional min/max bounds are checked in the stored component domain after sparse replacement.
Custom streams use the same checked base/stride, sparse index/value and implicit-zero accessors
as built-in streams. Each selected custom accessor contributes its base, sparse selectors and
sparse replacements to dependency closure, with its direct Accessor origin; fields on omitted
meshes do not authorize their external buffers. Canonical values and names outlive the private
document, and borrowed readers remain tied to the final Scene owner. Applications copy selected
typed elements into their own buffers when those buffers must outlive the Scene.

These contracts are covered by `crates/baozi-format-gltf/tests/custom_attributes.rs`.

### Resource-bounded indexed attribute sets

`TEXCOORD_n`, `COLOR_n`, `JOINTS_n` and `WEIGHTS_n` require an ASCII decimal U32 suffix spelled
`0` or a nonzero digit followed by digits. Signs, leading zeros, an empty suffix, fractional
spellings and U32 overflow are invalid. Each present semantic family starts at zero without gaps;
JOINTS and WEIGHTS additionally require a partner for every set. These selected checks run before
dependency IO.

The importer walks the sorted descriptors that actually exist. It does not allocate a bitset or
vector indexed by the largest supplied suffix, and it has no special boundary at set eight.
Contiguous TEXCOORD_0 through TEXCOORD_8 and COLOR_0 through COLOR_8 are admitted within resource
limits. An isolated set numbered 4294967295 fails continuity without a huge allocation. The
limits `max_attribute_streams_per_primitive`, `max_total_vertex_attribute_streams` and
`max_total_vertex_attribute_cells` count actual streams and logical vertex cells before selected
dependency IO; work, live storage and canonical payload limits remain authoritative throughout
materialization. Canonical material bindings retain their separate UV-set representation bounds.

`crates/baozi-format-gltf/tests/attribute_sets.rs` covers the ninth set, gaps, malformed and huge
suffixes, and stream/cell denials before dependency IO. The external assets consumer's
`selected_gltf_depth_survives_topology_only_preparation_and_detached_buffers` test joins explicit
scene selection, two skin palettes, sparse morphs, animation targets and exact custom fields
through public topology-only preparation and application-owned output. It preserves missing
normals rather than generating a frame to bypass consumer policy.

### Complete influence sets

Each selected primitive must provide both JOINTS_n and WEIGHTS_n for each set, with contiguous
set indices starting at zero. JOINTS uses U8/U16 VEC4 without normalized conversion; WEIGHTS uses
F32 or normalized U8/U16 VEC4. Every accessor has the primitive's complete Position count and
passes shared dense/sparse layout checks. All contributing accessor/buffer references,
including higher-set sparse dependencies, remain part of selected resource closure
and source inventory. No permanent contributor graph is constructed.

The importer writes all `4 * set_count` lanes per Vertex to existing variable influence rows.
Order is ascending set index, then source lane; `source_order` is `4 * set + lane`. Zero and
signed-zero weights remain present. Import performs no compaction, truncation, joint merging,
sorting of the output rows or weight normalization. Every lane must address every selected skin's
palette for instances sharing that logical mesh, including lanes with zero weight.

Weights must be finite and non-negative, and positive-weight joint indices must be unique across
all sets of each Vertex. If all weight sets use normalized integer storage, the complete raw sum
must be exactly one: U8 components contribute `value * 257` and U16 components contribute `value`,
for a total of `65535`. If any set uses F32, preserve the exact converted values; rows whose F64
sum differs from one by more than `2e-7 * positive_lane_count` produce one summary warning per
primitive (`gltf.influence_weight_sum`). A warning does not normalize or authorize semantic loss.

Preflight checks the aggregate logical influence count `4 * vertex_count * set_count` across
selected primitive definitions against `max_influence_cells` before dependency IO; shared instances
do not multiply stored rows. Row widths, individual and aggregate CSR endpoints/offset counts must
fit canonical U32 domains. Materialization admits that complete InfluenceCells count and bounded
WorkUnits before storage reservation. Temporary storage consists of borrowed iterators per set and
one reusable row scratch for joint uniqueness; no full per-set joint/weight copies are retained.
The scratch sort is metered and cancellable, while canonical row order stays unchanged.

These rules follow the [Khronos skinned mesh attribute contract](https://github.com/KhronosGroup/glTF/blob/59ecbdba704206bb656965ab4e202881806066f1/specification/2.0/Specification.adoc#skinned-mesh-primitive-attributes).

## Text Preflight, Resource Accounting, and Cancellation

This preflight uses document admission because JSON is a document grammar rather than a
line-record grammar.
The common `ConformedTextInput` handles forward text records and replacement recovery; it does not
enforce JSON duplicate-key semantics, nesting and scalar-length limits, or GLB chunk and padding rules.
The importer uses one borrowed, bounded JSON/GLB admission path that preserves
container-relative raw ranges and exposes the validated BIN chunk separately. Reader events build
typed declarations directly; the private document retains their borrowed source strings and ranges,
without a global structural index or an extra GLB BIN copy.

- Objects interpreted by the selected-profile decoder reject equal decoded direct member names,
  including escaped/literal aliases. The failure retains the later quoted key's original range.
  Unknown and extras descendants are grammar-checked opaque values: their keys are not collected,
  classified or sorted for uniqueness. Raw extras retain repeated names exactly. This profile does
  not implement last-wins replacement of interpreted fields and their source/payload contributions.
- JSON has no aggregate token, object, or array count quota. Source consumption admits work in
  at-most-4096-byte windows before scanning; decoded-key comparisons admit their own bounded work
  before comparing. The iterative reader retains its nesting-depth limit of 256 and enforces
  `max_token_bytes` on individual raw string contents, numbers and literals. Typed numeric decoding
  keeps its finite and precision checks. Removing lexical totals changes source-shape acceptance
  and attempted work totals; it does not publish a Scene or weaken actual storage admission.
- Plain `.gltf` counts the complete JSON document against `max_decoded_utf8_bytes`. GLB counts only
  its JSON chunk; the 12-byte container header, chunk header, and BIN chunks are excluded from the
  decoded-text surface.
- JSON UTF-8 validation is incremental and polls for every at-most-4096-byte window. An incomplete
  code point at a window edge carries its at-most-three-byte prefix into the next validation window.
  The JSON slice remains borrowed, so decoded-text admission creates no fictitious live allocation;
  the grammar-frame and interpreted-key scratch, typed tables, nested collections and decoded escaped strings have their
  actual metered owners. GLB BIN bytes remain part of the admitted primary snapshot, with no
  second full-buffer copy or copy work. Selected accessor decoding and encoded-image
  retention still account for their actual work and storage.
- A leading UTF-8 BOM is forbidden on the JSON surface. Invalid UTF-8 and BOM evidence use raw
  container-relative offsets: zero-based within a plain `.gltf`, and based at the GLB JSON payload
  offset within `.glb`.
- Base64 data-URI whitespace/padding validation is a single forward scan with a control poll for every
  at-most-4096 encoded bytes. Decoding uses independent 4096-byte chunks, a multiple of four, and
  polls before each chunk. Offset-bearing decode errors add the chunk start to the library-local
  offset before producing format evidence.
- Source parsing and accessor/authoring loops use direct `ParseContext` services with bounded byte
  or element batches. `charge` and `charge_batch` admit attempted work before the corresponding
  parser body; they do not claim that an unobserved body physically completed. Attempted caps
  still apply to every dimension. Actual host IO, canonical publication and retained work keep
  their own consumed evidence, while cancellation stops at the next bounded checkpoint.
- Geometry preflight checks `max_vertices`, `max_attribute_streams_per_primitive`,
  `max_total_vertex_attribute_streams`, `max_total_vertex_attribute_cells`, and
  `max_total_topology_cells` with checked arithmetic before buffer dependency IO and full numeric
  storage allocation. glTF does not also emit `Vertices`, `AttributeStreams`, `AttributeCells`, or
  `TopologyCells` during decoding. All base attributes, custom U32 values and explicit indices use
  borrowed `GeometryValueSource` descriptors. The checked writer's original operation admits
  bounded source reads and final writes; the eliminated full F32/U32 transport pools and their
  decode/copy admissions are absent. Sparse qualification retains `WorkUnits`, and influence
  decoding retains its `WorkUnits` and `InfluenceCells` admissions.
- Source bindings retain immutable buffer spans, checked stored-bound declarations and copied
  interpretation. Fields referencing the same actual Accessor and role reuse that binding;
  Position, Normal, Tangent, Color, data and index-position-domain roles remain distinct.
  Repeated base attributes with the same binding and identical declared lanes/count explicitly
  share the first attribute's final numeric owner. Each descriptor retains its own semantic,
  source origin and conventions. A different role or declaration uses its own checked source
  path; no accessor-wide byte deduplication bypasses direction, color or cardinality checks.
  Only defining attributes drain the source; attribute counts and logical cell limits still
  count every use. Index, morph and animation payloads keep their existing ownership.
  A single extraction-local cursor holds the active field's partial tuple, sparse position,
  observed bounds and scalar progress. Reading offset zero creates a fresh cursor from the
  immutable binding; contiguous reads advance that cursor without rescanning a sparse prefix.
  Stored and decoded values, complete tuple semantics and final bounds remain checked even when
  scalar blocks cross tuple boundaries. Buffer owners live through synchronous submission, while
  the typed document and prepared contracts are released beforehand. Source failures preserve the
  original glTF code, accessor index and bounded reason through the existing format-failure
  capture path; they do not produce a Scene validation result.

These contracts are exercised by `crates/baozi-format-gltf/tests/text_preflight.rs` and
`crates/baozi-format-gltf/tests/limits.rs`.

## Bounded Format Failure Evidence

`GltfFailure` is a crate-private synchronous evidence producer. Its human reason uses a sanitized
70-byte inline buffer rather than a heap-backed `String`. The selected `ParseContext` copies the stable
code, detail keys, string values, and scalar details into Baozi-owned `FormatFailureEvidence`, then
destroys the producer before returning the sealed envelope. A transient `std::str::Utf8Error` is used
only to compute the container-relative offset and bounded reason; neither it nor a glTF wrapper is
retained.

The public standard-error chain is exactly `FormatFailureEnvelope -> FormatFailureEvidence -> None`.
There is no backend downcast target, backend vtable, or plugin-owned destructor after packing. Inline
storage, sanitization, bounded packing, teardown, and source-chain termination are covered by the unit
and import-contract tests.

## Explicit Restrictions

- Images whose bytes come from the same range of a GLB or external snapshot share one encoded
  payload in the Scene. An external image URI can also share with a view spanning that snapshot.
  Each declaration retains its Image ID, name, media type, source origin and texture bindings.
  Data URIs decode into import-owned storage for the same writer. Admission for typed extension
  payloads follows the owner and sites in Supported Profile above.
- Unsupported selected extension payloads are explicitly rejected with original raw byte
  ranges. A supported extension at an unsupported owner/site is rejected as well. Unselected entity
  payloads remain scope omissions. A selected texture with optional `KHR_texture_basisu` uses
  its core `texture.source` fallback. Its alternate KTX2 image stays outside the dependency
  closure. This case and optional declarations without selected payloads emit
  `gltf.extension_uninterpreted_declaration`. A required BasisU extension or a selected texture
  without a core image source still returns a capability error.
  [Khronos BasisU fallback](https://github.com/KhronosGroup/glTF/blob/8e798b02d254cea97659a333cfcb20875b62bdd4/extensions/2.0/Khronos/KHR_texture_basisu/README.md#usage)
- The current `SourceScopeRecord` includes ADR 0039's typed selection outcome, camera rows, and
  animation-sampler rows. Entity-level extension rows, typed extension-reference closure for
  reference-bearing schemas, and a sealed bridge for stable canonical dependency evidence remain
  outside this profile. Selected source identities and the complete resource observation report
  are compiled and tested, global extension declarations are gated, and GLB BIN
  data stays borrowed until selected buffer materialization. Canonical dependency identities remain
  session-opaque; the resource observation report retains resolver stability evidence.
- The selected-profile document remains private. Canonical authoring reads the bounded normalized
  model after document tables and decoded strings have been released.

## Descriptive Source Extras

Each selected `extras` property creates one source-object-owned metadata value. The key names its
schema site, and `MetadataValueRef::Bytes` exposes media type `application/json` and the original
JSON value bytes. The [upstream extras schema](https://github.com/KhronosGroup/glTF/blob/main/specification/2.0/schema/extras.schema.json)
allows any JSON type. There is no parse/reserialize step: null, booleans, strings, numbers, empty
containers, Unicode escapes, number spelling, and internal whitespace remain distinct. An absent
property produces no entry. The source object's versioned locator addresses the original object
range in primary bytes, including the GLB JSON chunk offset.

Direct object extras use `org.baozi.gltf:extras`; asset extras use
`org.baozi.gltf:asset-extras` on the document source identity. Other nested sites use these suffixes
under `org.baozi.gltf:`:

| Source owner | Nested-site key suffix |
| --- | --- |
| Material | `pbr-metallic-roughness-extras`, `unlit-extras`, `emissive-strength-extras`, `clearcoat-extras`, `sheen-extras` |
| Material, for each admitted binding prefix below | `<binding>-texture-extras`, `<binding>-texture-transform-extras` |
| Document punctual-light inventory | `punctual-lights-extras` |
| Node punctual-light attachment | `punctual-light-extras` |
| Light spot payload | `spot-extras` |
| Accessor | `sparse-extras`, `sparse-indices-extras`, `sparse-values-extras` |
| Animation channel | `target-extras` |
| Camera | `orthographic-extras`, `perspective-extras` |

Binding prefixes are `base-color`, `metallic-roughness`, `normal`, `occlusion`, `emissive`,
`clearcoat`, `clearcoat-roughness`, `clearcoat-normal`, `sheen-color` and `sheen-roughness`.
Extension-specific nested extras require their admitted parent owner/site.
Unknown extension objects remain subject to the explicit extension rejection policy; data nested
inside extras, including a property named `extensions`, is inert JSON. Extras do not create
canonical material, animation, or reference behavior.

Only the selected source closure is retained. Extras belonging to omitted objects are scope
omissions, and shared accessors/buffers or other source objects are not duplicated onto all their
canonical consumers. Source metadata survives canonical edits even when an associated derived
attribute is deleted. See [metadata readers](../model/reading-scenes.md#metadata-and-source-objects)
for lifetimes and ownership.

Before dependency IO, the selected extras lower-bound preflight checks entry count against
`max_metadata_entries`, each key against `max_string_bytes`, and summed key, MIME, and payload
bytes against `max_canonical_string_bytes`. The entry-count failure retains the named
`max_metadata_entries` resource reason. Core separately admits the complete metadata batch,
including other source properties, with the same entry and byte limits and its original typed
validation errors. `max_metadata_entries` and `max_lights` each default to 100,000,000 and constrain
actual selected output. Descriptors and retained payload storage remain metered and centrally validated.

## Version Metadata and Resource URIs

Version and URI rules follow the
[glTF asset and URI specification](https://github.com/KhronosGroup/glTF/blob/main/specification/2.0/Specification.adoc)
and the [asset schema](https://github.com/KhronosGroup/glTF/blob/main/specification/2.0/schema/asset.schema.json),
with the explicit restrictions listed below.

- The JSON document and `asset` must be objects. `asset.version` is a required string;
  `asset.minVersion` may be absent but must be a string when present, including in a GLB JSON chunk.
  Arrays and explicit null version properties are rejected. Version components are ASCII decimal
  integers in `0..=999999999` separated by one dot. Leading zeros are allowed in either component.
  Comparisons are numeric, and `minVersion > version` is an invalid document.
- The supported asset profile requires major version 2. Future 2.x minor versions remain compatible
  when no minimum is declared, or when the declared minimum is `2.0`. A different major version,
  including one paired with `minVersion: "2.0"`, or any other well-formed minimum is an unsupported
  profile, reported as `gltf.unsupported_feature`. Invalid syntax, types, or minimum ordering use
  `gltf.invalid_document`. Reasons identify `asset.version` or `asset.minVersion` as applicable.
  Schema/version validation is charged to `WorkUnits` before dependency IO; typed tables,
  decoded strings and validation scratch use their actual metered owners.
- Selected external buffers and images share one relative IRI path decoder. Literal non-ASCII
  characters and their UTF-8 percent encodings identify the same resource. Escapes are decoded
  exactly once; `+` stays a literal plus sign, and `%252F` identifies literal `%2F` filename text.
  `max_string_bytes` bounds the authored URI, and `max_path_length` bounds the decoded reference.
  An escaped `#` is filename text rather than a fragment. Malformed escapes, invalid decoded UTF-8,
  control characters, and unescaped ASCII whitespace are `gltf.invalid_reference` failures.
  Selected external paths pass these checks before any dependency is acquired. A path-limit
  failure in a later selected buffer therefore precedes acquisition and dependency-count admission
  for the earlier buffers. Successful dependency requests retain source order.
- URI schemes other than the supported embedded `data:` profile, authorities, absolute paths,
  query/fragment parameters, and backslashes are unsupported. Percent-encoded separators, colons,
  and complete `.` or `..` path segments are also explicitly unsupported; decoding cannot silently
  introduce path structure. These failures use `gltf.unsupported_feature`, with a `buffer-uri` or
  `texture-uri` subject and the source buffer/image index. Filename restrictions enforced by
  `AssetPath` and the host resource policy continue to apply.
- Literal `.` and `..` path segments remain subject to the existing logical path normalization,
  root-escape checks, and dependency authorization. The resolver and input graph receive the
  once-decoded logical reference. Every dependency is still acquired through the primary origin
  capability and its declared role; decoding grants no resource authority. The primary resource
  observation describes the original JSON byte snapshot. Only selected resources enter this URI policy.
- Embedded data URLs retain the bounded base64-only profile. The case-insensitive `;base64` marker
  must be the final metadata item immediately before the comma; a media type merely named `base64`
  is not that marker. Non-base64 and percent-encoded data URL spellings are explicitly unsupported
  and retain the source buffer/image index. Data URL grammar is defined by
  [RFC 2397](https://www.rfc-editor.org/rfc/rfc2397#section-3).

Import supplies the primary resource and registers selected external buffers and images from their
acquired snapshots. Suitable logical paths are kept verbatim as session-opaque labels. Import
generates a session-local label for paths that cannot serve as labels, including paths over 512
bytes and decoded filenames containing `#`. Literal `%` is kept when the path is admissible as a
label. The resolver and resource observation report use the actual logical path.

The URI and resource registration regressions are in `crates/baozi-format-gltf/tests/version_uri.rs`
and `crates/baozi-format-gltf/tests/resource_closure.rs`.
