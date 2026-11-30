---
status: accepted
date: 2026-07-12
updated: 2026-11-02
authors:
  - Codex
decision_type: architecture
depends_on:
  - docs/adr/0031-animation-skin-morph-and-deformer-contract.md
  - docs/adr/0049-fearless-architecture-reset-and-ecosystem-foundation.md
related:
  - docs/adr/0016-import-options-presets-and-configuration-precedence.md
  - docs/adr/0036-source-identity-provenance-and-metadata.md
  - docs/adr/0045-canonical-scene-ownership-construction-and-generation.md
  - docs/adr/0048-direct-source-facts-without-derivation-graphs.md
  - docs/adr/0011-format-support-tiers-and-compatibility-charter.md
  - docs/adr/0046-import-session-lifecycle-and-outcome-ownership.md
  - docs/adr/0047-operation-ledger-evidence-and-resource-accounting.md
  - docs/adr/0027-gltf-backend-ownership-and-replacement-policy.md
---

# ADR 0039: Source Document Scene Selection and Import Closure

This ADR owns source-scene selection and reference closure. ADR 0049 governs resource admission,
the owned scene, and the import outcome. The amendment history records earlier report and
provenance mechanisms as they existed at the time.
[Architecture charter](0049-fearless-architecture-reset-and-ecosystem-foundation.md)

## Context

A source document can declare several named scenes that share node, skin, animation, material, and
resource declarations. An import must decide which roots and resources belong to the projected
scene. This choice affects the meaning of retained references, the assets the importer opens, and
the diagnostics the caller receives about omitted semantics.

## Decision

A format with named source scenes owns its typed selection option. glTF exposes an explicit index
through `GltfOptions` and `GltfSceneSelection::Index`. Document-default selection uses the declared
default or the sole scene. With multiple scenes and no declared default, Strict requires an
explicit selection and Lenient selects scene zero with a diagnostic. With no declared scenes, the
glTF importer uses the validated parentless nodes as roots. An explicitly empty scene retains an
empty root list.

```mermaid
flowchart LR
    Request[Format-owned scene selection] --> Select[Resolve the scene or infer parentless roots]
    Select --> Roots[Ordered scene roots]
    Roots --> Structural[Descendant closure]
    Structural --> References[Check retained references and resource dependencies]
    References --> Canonical[Build and validate the owned Scene]
    Select --> Evidence[Selection and loss diagnostics]
    References --> Evidence
```

Validate document-level structure and required-extension declarations before materializing the
projection. Scene root indices, child links, multiple parents, and cycles are checked across the
whole source graph. Materialize the selected root list in source order and keep a source node once
when other declared scenes also reference it. The selected graph may contain several roots.

Retained resources follow forward references from the selected nodes:

- Nodes retain their cameras, lights, and mesh instances. An instance retains its logical mesh and
  optional skin. Primitives retain their material, topology, attribute, and deformation payloads.
- A retained material can reference textures, samplers, and images. Accessors and sparse accessors
  retain the required buffer views and buffers. Retained image references use inline or authorized
  external payloads according to the image load policy.
- A skin retains inverse-bind data and references nodes already in the structural closure. A joint
  or skeleton root outside that closure is an error in either import mode.
- A retained animation channel brings its target and sampler dependencies into the resource closure.
  Required extension references follow the owning extension's schema and must resolve within the
  projection. Optional extension handling follows the format's documented recovery policy.

Scope follows selected owners. Resource declarations cannot bring arbitrary unselected nodes into
the scene. Unselected payloads can remain unopened while graph validation and selected-resource
reference checks run.

A clip with no retained channels is outside the projection and is omitted as a whole. A clip with
both retained and out-of-scope channels fails in Strict. Lenient retains the in-scope channels in
source order and reports the removed channels in a scope diagnostic. Preserve the clip duration
using the retained keys and valid declared input maxima for removed channels, without opening
payloads solely to read the removed channels. A retained channel keeps its source timing and
interpolation.

Retained scene-level extras and source indices stay available through the format's metadata and
provenance interfaces. The import outcome carries diagnostics and observed asset accesses. A caller
that needs several declared scenes can import each projection separately. A multi-scene aggregate
would require its own decision.
[glTF profile](../formats/gltf.md) · [Scene and animation regressions](../../crates/baozi-format-gltf/tests/gltf/scene.rs)

## Considered Options

### Option A: Select the first declared scene when no default exists

An implicit selection hides excluded content. Strict requires a declared or explicit choice when
the document is ambiguous. Lenient provides the diagnosed recovery defined above.

### Option B: Always union all declared scenes into the canonical root

This avoids omission, but duplicates or shares source roots and leaves no faithful representation for
source scene variants in a single owned scene. Rejected.

### Option C: Typed explicit projection with a checked closure and source-scope evidence

This makes the selected source scene intentional, preserves the one-tree invariant, and makes every
excluded or lossy semantic observable. Chosen.

## Consequences

- Each format defines scene selection explicitly. A fallback for an ambiguous source document
  requires a documented recovery and a diagnostic.
- Source-scene selection stays format-owned while its closure, loss, provenance, and canonical-tree
  consequences are consistent across format adapters.
- glTF import tests must distinguish document default, sole scene, explicit selection, missing
  default, no-declared-scene roots, shared roots, skins, and mixed-target animations.
- A future multi-scene canonical aggregate requires a new ADR rather than extending a selector with
  an ambiguous `all` value.

## Risks and Mitigations

| Risk | Severity | Mitigation |
| --- | --- | --- |
| An ambiguous document selects an unexpected scene | High | Expose explicit format options, reject ambiguity in Strict, and diagnose the Lenient recovery. |
| Selection hides a meaningful reference | Critical | Check skin, animation, and extension closure against retained owners. |
| Source-scope evidence grows with omitted content | High | Bound diagnostics and observed asset entries through the import limits. |
| A later format needs real scene variants | Medium | Require a separate multi-scene aggregate decision. |

## Success Metrics

| Metric | Target | Measurement |
| --- | --- | --- |
| Selection determinism | Ambiguous glTF defaults fail in Strict and produce an ordered, diagnosed fallback in Lenient | multi-scene selection fixtures |
| Closure integrity | Every retained typed reference resolves inside the selected projection | skin, animation, and extension closure tests |
| Evidence completeness | Mixed-clip losses and observed asset reads appear in bounded import outcomes | scope and dependency fixtures |

## Acceptance Criteria

- Test glTF's declared default, sole scene, explicit index, Strict ambiguity error, and Lenient
  fallback warning.
- Test inferred parentless roots, empty declared scenes, shared roots, and source root order.
- Reject malformed nodes or scene roots outside the projection without opening unselected payloads.
- Reject skins and required references that escape the selected closure.
- Test both modes for mixed-target clips and verify retained channel order, declared duration, and
  untouched unselected sidecars. A clip wholly outside the projection is a scope omission.

## Sources

- [glTF 2.0 scenes and node hierarchy](https://github.com/KhronosGroup/glTF/blob/5ec16c42e5ed044f26ce2a5b741ed5c57cf622f3/specification/2.0/Specification.adoc)
- [glTF profile](../formats/gltf.md)
- [Scene projection source](../../crates/baozi-format-gltf/src/scene.rs)

## Amendment History

### 2026-11-01: Retain unlit fallback closure without unknown-payload loss authority

- Selected material-level `KHR_materials_unlit` uses the existing Unlit shading selector and
  creates no new reference edge. The MR base-color inputs and all authored lighting fallback
  factors/bindings remain retained, so their complete texture/image/sampler closure and provenance
  remain required. Unlit extras belong to the original material source identity.
- Unsupported optional payloads outside the selected closure remain scope omissions. Unsupported
  retained payloads fail even with `SourceSemanticLoss` permission until a typed schema owns a
  fallback mapping. Unsupported required extensions fail globally as before.
- Optional unsupported declarations without retained payloads produce only
  `gltf.extension_uninterpreted_declaration`, after selected-payload validation. This supersedes the
  earlier `gltf.extension_ignored` claim; it does not report nonexistent retained-domain loss.
- The unlit-material work defined the admitted slice. The glTF documentation records the
  supported material profile.
  [glTF profile](../formats/gltf.md)

### 2026-11-01: Deliver explicit frozen glTF selection and request evidence

- Affected: format-owned glTF options, public facade re-exports, root projection provenance and
  `SourceScopeRecord` request/outcome evidence.
- New: `GltfImportOptions` owns `GltfSceneSelection::{DocumentDefault, SceneIndex(u32)}` and a
  bounded version-one `org.baozi.gltf` / `import-options` codec. The canonical payload is a
  presence byte followed, when present, by a default/index tag and a little-endian u32 for the
  index variant. Preset and caller layers use ADR 0016's existing compiler; explicit default
  selection overrides a preset just as an explicit index does. The runtime type key changes
  from the no-options type to `GltfImportOptions`; no compatibility path is retained.
- New: `SourceScopeSelectionRequest::{DocumentDefault, ExplicitScene { scene_index: u64 }}`
  records the format-resolved request as shared report evidence. It is not a generic facade
  input selector. The source-scope builder requires request and outcome together and rejects
  an explicit index that differs from the declared-scene outcome or resolves to a parentless
  projection. The existing document-identity check remains mandatory.
- Selection evidence: the report retains the request, resolved outcome and typed selected/omitted
  counts. ADR 0048 removes the per-entity source-scope transcript and its digest.
- Source facts: retained declarations preserve their original source identities and direct origins.
  Synthetic roots and implicit samplers require no projection instruction or generated operation node.
- Failure ordering: malformed transport is a request-compile error before primary IO; an
  out-of-range source scene index is `gltf.invalid_reference` with `scene-selection` and the
  requested index, before dependency IO or source-scope publication. Ambiguous `DocumentDefault`
  returns `gltf.scene_selection_required`. Whole-document structural validation, selected
  closure, skin membership and animation-loss policy remain required for explicit requests.
- Integration: the existing decoder scene model defaults an omitted optional `nodes` list so
  legal empty scenes need no explicit empty array. Borrowed animation-channel metadata owners
  use retained global rows, independently of non-contiguous/repeated source channel ordinals;
  source identities and filtering provenance remain unchanged.
- Verification: the explicit-selection work recorded this slice's implementation and
  revision-qualified evidence. Current scope regressions exercise the public import path.
  [Scene regression tests](../../crates/baozi-format-gltf/tests/gltf/scene.rs)

### 2026-09-02: Admit typed `KHR_texture_transform` bindings

- Affected: selected glTF material closure, typed texture-binding semantics, and extension admission.
- New: selected base color, metallic-roughness, normal, occlusion, and emissive textureInfo payloads
  may carry `KHR_texture_transform`. Baozi compiles the offset, rotation, scale, and effective
  `texCoord` into one selected-material contract before dependency IO, then consumes that contract
  while authoring canonical material bindings. Contract storage grows only with selected materials.
- Policy: the extension must be declared in `extensionsUsed`; finite transform values and canonical
  UV-set bounds are mandatory. The schema adds no resource-reference edge, so this slice does not
  broaden the selected resource closure. Other entity-level schemas remain unsupported or ignored
  according to the global required/optional declaration policy.
- Verification: one required-extension fixture exercises all five textureInfo locations, the
  effective coordinate source, and canonical snapshot impact; missing declaration and out-of-range
  override fixtures fail before source-scope publication or dependency references.
- Deferred: extension source-scope rows, schemas with reference edges, extras, and complete
  dependency provenance remained pending for the later glTF admission review. Facade registration
  was outside this amendment.
- Review: 2026-09-02 typed texture-transform admission review.

### 2026-08-31: Gate global glTF extension declarations

- Affected: glTF JSON-root admission, backend validation ordering, and the development matrix.
- New: after `gltf::json::Root` deserialization and before `gltf::Document::from_json`, Baozi
  rejects empty or duplicate `extensionsUsed`/`extensionsRequired` names and requires every required
  name to appear in the used set. Borrowed names are copied only as metered references, sorted under
  a conservative `WorkUnits` bound, and released before scene projection.
- Policy at this slice: Baozi admitted no typed extension schema. Every required extension therefore
  returned `gltf.unsupported_feature` with subject `required-extension`; a non-required extension
  used its core fallback and emitted `gltf.extension_ignored` rather than disappearing silently.
  The 2026-09-02 amendment supersedes this statement for `KHR_texture_transform` only.
- Verification: declaration tests cover optional diagnostics, required typed failure, subset,
  duplicate and empty-name failures, exact sort-work budget failure, no premature source-scope
  publication, and complete temporary-storage release.
- Deferred: this declaration gate does not admit entity-level extension payloads, extension-reference
  closure, extension source-scope rows, or extras. Those semantics and complete dependency
  provenance still block glTF facade registration.
- Review: 2026-08-31 glTF global-extension admission review.

### 2026-08-24: Make selection outcomes typed report evidence

- Affected: `SourceScopeRecord` transport, source-scope digest framing, and glTF node preflight.
- New: the record exposes `SourceScopeSelectionOutcome` with a typed
  `DeclaredScene(SourceScopeSourceIdentity)` or
  `ParentlessNodeProjection(SourceScopeDocumentIdentity)` result. The document identity is the
  sanitized primary `AssetPath`; the declared-scene identity additionally carries the format-owned
  source scene index.
- New: selection metadata is included in the versioned source-scope digest, while the existing
  item/digest byte budgets continue to measure only observed source-entity identities. A builder
  rejects an outcome whose document identity does not match the originating parse scope.
- Impact: glTF no longer represents selection as an untyped `Option<usize>`, and zero-scene
  parentless-node projections are distinguishable from declared scene selection in success and
  failure reports.
- Review: 2026-08-24 source-selection evidence implementation review.

### 2026-08-24: Close the first glTF resource-closure evidence slice

- Affected: glTF selected-resource preflight, source-scope rows, and the development verification
  matrix.
- New: selected nodes now compile a bounded forward closure through meshes/primitives, materials,
  textures/images/samplers, skins, accessors/sparse accessors, buffer views, buffers, cameras, and
  retained animation sampler/data references before any dependency IO. Every declared source entity
  in those categories receives a stable selected/omitted row in source index order.
- Verification: resource-closure tests cover omitted external resources, exact work-budget failure,
  closure-phase cancellation before scope publication or dependency references, selected-reference
  failure precedence, source-index ordering, and selected data-URI or buffer-view image materialization.
- Deferred: typed extension closure, complete dependency provenance, and facade registration
  remained outside this slice.
- Review: 2026-08-24 glTF resource-closure evidence review.

### 2026-08-24: Isolate GLB BIN data from the bootstrap document backend

- Affected: glTF/GLB admission surfaces, backend allocation evidence, and selected buffer loading.
- New: GLB admission exposes separate borrowed JSON and optional BIN views over the metered primary
  snapshot. The bootstrap backend deserializes only the JSON view into `gltf::Document`; it no longer
  receives the GLB container or owns a copied blob.
- New: selected `BufferSource::Bin` resources are copied from the admission-owned BIN view through
  Baozi's metered buffer loader after source-scope publication. The opaque backend allowance is based
  only on JSON size plus its fixed structural allowance.
- Verification: the same JSON imported as `.gltf` and as a GLB with a large unreferenced BIN chunk
  consumes identical `ScratchBytes`, while `PrimaryBytes` records the exact container growth. Static
  mesh and animation GLB fixtures continue to materialize selected BIN-backed buffers.
- Deferred: typed extension closure, complete dependency provenance, sanitizer/abort evidence, and
  the remaining admission matrix still block facade registration.
- Review: 2026-08-24 GLB BIN ownership-boundary review.

### 2026-07-17: Own source-scope semantics without owning lifecycle transport

- Affected: front matter dependencies/related links, `Decision`, `Consequences`, and
  `Acceptance Criteria`.
- Previous: source-scene selection and closure depended normatively on the import lifecycle, while
  no decision uniquely owned the bounded `SourceScopeRecord` semantic schema and completeness rules.
- New: ADR 0039 exclusively owns the record's selection outcome, retained/omitted object-kind
  semantics, collapse authority, and completeness; ADR 0020 owns sealed lifecycle submission and
  success/failure transport, ADR 0022 supplies accounting mechanisms, and ADR 0036 owns identity,
  digest, provenance, and loss representations.
- Impact: format adapters and lifecycle code cannot redefine or partially publish source-scope
  evidence, while this decision gains no session, ledger, or report-construction authority.
- Review: 2026-07-17 source-selection and authority-graph review.
- Rationale: semantic evidence must have one owner independent of the mechanism that meters and
  transports it.
