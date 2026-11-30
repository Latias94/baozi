---
status: superseded
date: 2026-07-09
updated: 2026-11-10
authors:
  - Codex
decision_type: architecture
superseded_by:
  - docs/adr/0049-fearless-architecture-reset-and-ecosystem-foundation.md
depends_on:
  - docs/adr/0045-canonical-scene-ownership-construction-and-generation.md
  - docs/adr/0008-math-coordinate-units-and-numeric-policy.md
related:
  - docs/adr/0023-material-and-custom-attribute-extension-model.md
  - docs/adr/0036-source-identity-provenance-and-metadata.md
---

# ADR 0012: Material, Image, Texture, Sampler, and Color-Space Policy

## Context

The previous model combined image source bytes and sampler state in one `Texture`, then repeated a
new texture for each material slot. Assimp likewise exposes embedded bytes through
[`aiTexture`](https://github.com/assimp/assimp/blob/bcc62230fc0471475528d732f4ad108a59bb7f6c/include/assimp/texture.h)
and sampling/usage through material properties. That broad compatibility is useful evidence, but
conflating resource identity, sampling behavior, and material interpretation prevents faithful
reuse when one image is sampled in multiple ways or used once as color and once as data.

## Decision

Each primitive retains exactly one `MaterialAssignment`: `Unspecified`, `Authored(material)` or
`ImplicitDefault(material)`. Authoring uses producer-local material IDs; borrowed Scene reads
return generation-bound material views from that same value. `authored_material()` and
`effective_material()` derive from the assignment. The ambiguous optional `material()` reader
is removed, without a compatibility alias. Central validation checks both bound variants against
the material inventory, and geometry edits copy the tag with its material identity.

glTF publishes one shared generated PBR default when selected primitives omit a binding. It is
opaque and single-sided, with white RGBA base color, metallic and roughness factors one, zero
emissive and no texture bindings or name. An explicit empty source material remains authored.
The generated default has existing Generated provenance parented by the primary document;
it does not invent an authored material object or increment authored source-scope counts.
The assignment tag participates in the core-owned draft-v1 Scene snapshot consumed through
`ValidatedScene`, distinguishing equal effective factors with different source presence. A producer
with no normative default may retain `Unspecified`.

The canonical scene has three separate dense identities:

- `Image` identifies one immutable encoded-image range in the Scene-owned byte pool, with an
  optional media type. Source identity and digest evidence belong to the owning profile. Decoded
  pixels are not required for model import success and, if introduced as a cache, use ADR 0032's
  derived-data contract.
- `Sampler` identifies minification, magnification, mip filtering, and address modes. An explicit
  canonical default sampler exists when the source omits one.
- `Texture` pairs exactly one `ImageId` with one `SamplerId`. It has no material role or color-space
  interpretation.

`TextureAddressMode::Decal` is an explicit coverage rule: if any Decal axis of the transformed UV
lies outside the closed `[0,1]` interval, the binding is inactive and the underlying material value
is retained, including opacity and normal behavior. Skip sampling, color transfer, strength and
factor combination for that inactive binding. Within the interval, that axis samples as
`ClampToEdge`, including filter footprints at its boundary. Other axis modes retain their own
behavior. This does not choose an implicit border color and is distinct from `ClampToBorder`.
It admits the original MTL `-clamp on` single-copy/underlying-material behavior without asking an
OBJ consumer to reinterpret an unrelated sampler category. The retained sampler, central typed
model, public readers, deterministic snapshot and Scene edits carry the same mode.

A material `TextureBinding` references `TextureId` and owns usage semantics: role, zero-based
`uv_set: u16`, transform, channel mapping, color interpretation, scale/strength, blend operation
when representable, and bounded source key. Coordinates come only from that UV set. There is no
coordinate-source enum, generated object-position/normal mapping, reflection-vector mapping, or
replacement wrapper. The UV index admits the complete `0..=65535` range independently of any one
primitive's UV stream count; it does not imply that a primitive has that stream. Public
`MaterialBindingAuthoring::try_from_parts` takes the index directly, and `MaterialBindingRef::uv_set`
returns `u16`.

An adapter with a wider source index must check narrowing before authoring. glTF checks the
effective `u32` `texCoord`, including a `KHR_texture_transform` override, with `u16::try_from` and
retains its material/slot-qualified out-of-range failure. OBJ diffuse bindings select UV set zero.
An unrepresented generated-coordinate behavior requires explicit unsupported/loss evidence; its
name or descriptive metadata does not define a sampling contract.

Texture bindings are an ordered, material-owned semantic sequence. Stored order preserves source
order; a source key identifies a source slot but never determines order or authority. Every canonical
v1 role admits exactly one binding in a material workflow and uses `Replace`. The current appearance
domain is closed: a second binding for a role or an unrepresented behavior requires explicit
unsupported/loss evidence. Introducing a layer descriptor requires a concrete producer, owned typed
storage, central validation, snapshot traversal, and edit/remap rules in the same change. Its contract
must define accumulator seed, factor combination, strength meaning, allowed blend operations, and
unique layer authority. A bare schema identifier does not supply those semantics.

Equal texture, image, URI, source-key text from another material, or sampled content never authorizes
binding deduplication or reordering. Canonical roles reject incompatible color/data interpretations;
image encoding/profile claims remain preserved separately and produce diagnostics rather than
implicit pixel conversion.

The canonical two-dimensional transform uses column-vector semantics:
`uv' = offset + R(rotation_radians) * (scale component-wise-multiplied by uv)`, rotating about
`(0, 0)` in the declared UV coordinate basis. Adapters convert source pivot, origin, sign, and
operation order into this form. An unrepresentable source transform requires explicit
unsupported/loss evidence until a complete behavior descriptor is admitted.

```mermaid
erDiagram
    IMAGE ||--o{ TEXTURE : sampled_by
    SAMPLER ||--o{ TEXTURE : configures
    TEXTURE ||--o{ TEXTURE_BINDING : used_by
    MATERIAL ||--o{ TEXTURE_BINDING : owns

    IMAGE {
      ImageId id
      ImagePayload encoded
      SourceIdentity source
      MediaType media_type
    }
    SAMPLER {
      SamplerId id
      Filter filter
      AddressMode address
    }
    TEXTURE {
      TextureId id
      ImageId image
      SamplerId sampler
    }
    TEXTURE_BINDING {
      TextureRole role
      ColorInterpretation color
      u16 uv_set
      ChannelMapping channels
    }
```

Material factors are linear numeric values. A binding declares whether sampled values are sRGB
color, linear color, or uninterpreted data. Base-color, diffuse, and emissive bindings default to
sRGB only when the format specifies that rule or the format's normative convention does. Normal,
metallic, roughness, occlusion, mask, height, and displacement bindings are data. Image-level ICC,
transfer, or encoding metadata records what bytes claim; it does not replace the binding's usage
interpretation.

Canonical v1 role semantics are explicit. Checked material and binding authoring constructors
establish required factor groups, declared role, color/data interpretation, channel mapping,
lane count and strength before those immutable values enter Scene construction. The initial
writer retains that invariant without repeating the same semantic checks; it still validates
names and writes actual bounded rows/text. Destination relations establish resource references,
binding ownership and conflicting material authority without decoding an encoded `Image`.
Samples are decode/evaluation-time values taken after channel mapping
and any declared color transfer. The decoder/evaluator rejects non-finite or role-incompatible
sample values with a typed decode/evaluation failure rather than clamping them; import success does
not claim that encoded samples were decoded or validated.

| Role | Required sampled lanes | Canonical combination |
| --- | --- | --- |
| Base color, diffuse | RGB or RGBA color | linear sampled RGB multiplied component-wise by its typed material factor and a binding strength in `[0, 1]`; mapped alpha contributes only through the opacity rule below |
| Specular | RGB color | linear sampled RGB multiplied component-wise by its typed material factor and a binding strength in `[0, 1]` |
| Emissive | RGB color | linear sampled RGB multiplied component-wise by the authored emission factor, effective material emissive strength, and nonnegative finite binding strength; each multiplier is applied once |
| Sheen color | RGB color | linear sampled RGB multiplied component-wise by its nonnegative finite material factor and nonnegative finite binding strength |
| Metallic, roughness, clearcoat, clearcoat roughness, transmission, sheen roughness | one data lane in `[0, 1]` | unit-interval material factor multiplied by the sample; canonical binding strength is one |
| Metallic-roughness | exactly two explicitly mapped data lanes in `[0, 1]` | metallic and roughness factors multiply their named lanes independently; canonical binding strength is one |
| Occlusion | one data lane in `[0, 1]` | with strength `s` in `[0, 1]`, factor is `1 + s * (sample - 1)` |
| Opacity | one data lane in `[0, 1]` | effective opacity is material opacity times active base/diffuse alpha times `1 + s * (sample - 1)`, with strength `s` in `[0, 1]` |
| Normal, clearcoat normal | two or three data lanes | finite signed strength scales tangent-space X/Y before checked normal reconstruction/normalization; no color transfer applies |
| Height | one finite data lane | scalar bump height with finite signed dimensionless strength; no normal reconstruction or Scene-unit scaling is implicit |
| Displacement | one finite data lane | signed Scene-unit offset is `sample * strength`; nonzero bias or unknown units require an admitted schema or explicit loss/failure |
| Thickness | one data lane in `[0, 1]` | nonnegative Scene-unit material thickness multiplied by the sample; canonical binding strength is one |

For a positive Scene-unit conversion ratio `s`, present material thickness and Displacement
binding strength each become `f32(f64(value) * s)`, using ADR 0008's checked single-rounding length
conversion. Displacement remains signed; handedness does not add a `det(Q)` factor. Signed zero is
preserved, and overflow or nonzero underflow to zero rejects the conversion at the material or
binding location. Every other factor, optional factor-group presence, alpha cutoff, and binding
field retains its exact bits. In particular, Thickness binding strength remains one, normal-map
strengths remain dimensionless, and UV indices/transforms do not change with Scene units or axes.

`MetallicRoughness` is mutually exclusive with either separate `Metallic` or `Roughness` authority in
the same material workflow. The declared `ShadingModel` selects the active base-color or diffuse
factor family. `Opacity` is an explicit multiplier under the formula above, not a competing override
of mapped color alpha. Any other cross-role combination that writes the same evaluated factor is
rejected until a complete typed descriptor defines and validates the composition.

For the glTF `KHR_materials_unlit` producer, `ShadingModel::Unlit` selects MR base color, the
`BaseColor` binding and vertex color, with the retained alpha coverage and double-sided behavior.
Other MR/emissive factors and lighting bindings remain original fallback source truth; they are not
active unlit inputs. Their resources remain retained and required when authored. Public factor and
binding readers expose all retained values, so a consumer first selects the shading model before
evaluating roles. This format-owned base-color guarantee does not impose an MR factor group on every
cross-format Unlit material or introduce a second factor authority.

`Height` represents scalar bump height under the dimensionless contract above; it does not
implicitly define displacement distance, a surface direction, or a normal reconstruction.
`Lightmap` is not a canonical v1 role because it conflates irradiance color, ambient occlusion,
shadow masks, and engine-specific baking products. A format maps the actual semantic to a precise
role or reports unsupported/loss. Historical slot names are never behavioral authority.

PBR base/diffuse/specular colors, metallic, roughness, glossiness, and opacity use the closed unit
interval. Metallic-roughness base RGB uses F32, and base alpha uses F64. Alpha cutoff is a
finite, nonnegative F64 threshold. A cutoff above one masks even a fragment whose alpha is
exactly one. The Scene retains the authored base alpha and cutoff without clamping.
Emissive and legacy ambient/diffuse/specular/emissive values are finite and nonnegative and may
exceed one to preserve high-dynamic-range source truth; legacy shininess is finite and nonnegative.
Canonical construction never clamps a source value into range.

Typed material fields cover stable cross-format concepts. Legacy fields remain source truth and PBR
approximations never erase them. Rare or source-specific properties use ADR 0023's bounded,
namespaced extension values only when they are descriptive. A source texture behavior without a
represented canonical role returns structured unsupported/loss evidence under caller policy.
Producerless `Namespaced` variants and empty schema-snapshot placeholders are not retained in the
appearance API. Metadata alone never pretends to preserve rendering behavior and no unknown role is
mislabeled as known. ADR 0023 defines the admission requirements for a future typed descriptor.

### Typed factor groups and authored emission (2026-11-02 amendment)

`MaterialFactors` is the single inline authority shared by authoring, retained storage, validation,
public reads and detached application output. Its named assembly methods take checked leaf values;
there is no positional supplemental constructor, compatibility alias or parallel factor bag.
Metallic-roughness, specular-glossiness and legacy workflows retain their existing optional groups.
Clearcoat, transmission, thickness and sheen are independent optional typed groups. Absence and
an explicitly present default remain distinguishable even when their effective shading is equal.
Thickness can be authored independently of transmission; it is measured in the current Scene unit.
Core sheen color retains the existing finite nonnegative HDR domain. A format producer applies
its narrower source rules without changing that cross-format domain.

`EmissionFactors` always retains raw factor RGB and independently retains `Option<f32>` strength.
Absent strength has effective multiplier one; `Some(1)` remains authored presence. Zero strength
does not delete a factor, texture, binding or source resource. The derived `effective_rgb()` helper
multiplies in F64 so two valid HDR F32 operands do not overflow a cached F32 result. No effective
value replaces authored storage. Signed zero and representable subnormals remain unchanged.
An inactive texture binding contributes nothing under the existing Decal/activity rule; without
an active emissive texture the texture and binding multipliers are one.

Selected glTF emissive-strength objects, including an empty object with default strength one, use
that same value. The producer rejects the extension's forbidden Unlit combination before opening
dependencies. Core can still retain legitimate cross-format Unlit fallback factors and bindings.

Actual row layout accounts for inline optional fields once. Semantic scalar admission counts only
present groups and strength, while the snapshot projects forty fixed slots with explicit group
presence and positive-zero padding for absence. The base alpha slot uses F64 bits, and the other
slots use F32 bits. Authored emission strength occupies the final slot. Presence and raw bits
contribute to the full digest even when preview is disabled. These semantics apply to the draft-v1
snapshot. Historical measurements remain bound to their original source and encoding.

`AppearanceStorage` is an inline root in `SceneTables` with two independently retained shared
children. `AppearanceRows` owns exactly five Vec tables: images, samplers, textures, bindings, and
materials. `AppearancePayloads` owns exactly two contiguous byte pools: encoded image bytes and
UTF-8 text. Neither child is duplicated in another appearance model. Shared domain values serve
authoring, central validation, and public reads directly; duplicate `*Kind` enums and
channel-mapping wrappers are unnecessary. Images preserve source identity independently of equal
content. Text is ordered by image media declarations, binding source keys, then material names;
optional empty names remain distinct from absence. Readers borrow the actual pools without a
record decoder or projection.

An edit with unchanged appearance shares both children. A unit conversion that changes a thickness
or displacement value rebuilds only `AppearanceRows`; it shares the exact `AppearancePayloads`
owner, preserving image and text addresses. The appearance replacement allocates no payload pools,
copies no image/text bytes, and contributes zero rebuilt name bytes. Correspondence requires
payload-owner pointer identity as well as the complete expected row values; equal bytes in a new
owner are insufficient. ADR 0045 defines actual physical admission: leaving the existing image/text
pools in the Scene adds no new backing charge. The independent initialized-representation quota is
retired; actual logical and metadata limits remain.

Closed material and binding behavior values are owned by their semantic values; only names and
descriptive source keys borrow producer text. This keeps authoring lifetimes tied to actual text
ownership and permits temporary validated behavior values without reference scaffolding.

Semantic snapshots keep the existing UV framing: coordinate-source kind zero followed by the UV
index encoded as `u32`. Replacing the enum with a direct `u16` index changes no UV transcript bytes
and requires no snapshot revision change. Removed generated-coordinate variants have no canonical
snapshot encoding.

Embedded and external images use the same owned payload shape. External resolution occurs through
the import session, which authorizes and snapshots the exact encoded bytes before transferring them
to the scene. A sanitized source locator and source identity remain provenance only: they are
not a resolver capability, do not promise equal future content, and are not required for result
availability. The canonical scene does not require PNG, JPEG, WebP, KTX, DDS, or EXR decoding.

## Considered Options

### Option A: One texture object per material slot

This is easy for importers, but duplicates image bytes and sampler state and cannot express shared
identity accurately. Rejected.

### Option B: Image plus role-specific texture objects

This separates bytes but still puts color space and role on a reusable texture, making the same
image/sampler pairing impossible to use with different interpretations. Rejected.

### Option C: Image, sampler, texture, and material binding

This mirrors the independent concepts used by modern formats while still representing Assimp-style
legacy slots and embedded payloads. Chosen.

### Option D: Unordered role bag with filename or content deduplication

This appears convenient for legacy slots, but destroys layer evaluation order, aliases equal-looking
resources across different material authorities, and cannot represent source transform conventions.
Rejected.

## Consequences

- Importers deduplicate identities only when the source identities are genuinely shared; matching
  filenames alone are insufficient.
- Material snapshot tests must cover the full binding, not just a URI and role.
- Image decode and GPU upload stay outside canonical import success.
- The breaking cutover deletes the combined image/sampler `TextureSource` model rather than keeping
  parallel legacy types.

## Risks and Mitigations

| Risk | Severity | Mitigation |
| --- | --- | --- |
| More IDs complicate simple rendering | Low | Provide convenience access from a binding to its texture, sampler, and image. |
| Color interpretation conflicts with embedded profiles | High | Preserve both claims, diagnose conflict, and never transform pixels implicitly. |
| External resource identity leaks host paths | High | Use sanitized logical resource identity and keep backend handles/report details private. |
| Legacy blend semantics are not representable | Medium | Return explicit unsupported/loss evidence; admit a future descriptor only with complete production, validation, snapshot, and remap support. |
| Layer order or authority is inferred from a map/key | High | Preserve material-owned sequence order and canonical single-role authority; reject unrepresented layers. |
| Combined and separate roles both write one factor | High | Enforce the canonical cross-role mutual exclusions and opacity composition rules before publication. |

## Success Metrics

| Metric | Target | Measurement |
| --- | --- | --- |
| Identity separation | One image can participate in multiple sampler pairs and binding interpretations without byte duplication | shared-image fixture and allocation counts |
| Session independence | Every published image's encoded bytes remain readable after import resources are dropped | external/embedded/data-URI lifetime tests |
| Color correctness | Color/data interpretation exists only on bindings and never silently transforms encoded bytes | binding snapshots and decode-spy tests |
| Binding fidelity | ordered bindings, source keys, and represented source transforms survive canonical snapshots; unrepresented layers fail explicitly | material and UV-transform fixtures |

## Acceptance Criteria

- A fixture reuses one image with two samplers without duplicating image content.
- A fixture reuses one texture as both color and data through two bindings with distinct semantics.
- Embedded compressed image import succeeds without image decoding.
- External encoded image bytes remain owned and usable after the import session and resolver are
  dropped; changing the reload target does not change the published payload.
- Normal/data bindings never receive implicit sRGB conversion.
- Canonical-role import fixtures cover every declared lane count, color/data compatibility,
  unit-range factor, nonnegative HDR factor, role formula, unit, and finite signed
  normal/displacement strength without requiring image decode; invalid declarations fail rather than
  clamp.
- Separate decode/evaluation fixtures cover role-specific sample finiteness and ranges; invalid
  decoded samples produce typed failure and never retroactively turn encoded-image import into a
  decode requirement.
- Scalar bump-height fixtures preserve one finite data lane and finite signed dimensionless
  strength, including zero, without implicit normal reconstruction or Scene-unit scaling.
- A source `Lightmap` slot cannot enter as a generic canonical role: precise irradiance, occlusion,
  and other known uses become precise roles or admitted schemas, while unknown uses produce explicit
  unsupported/loss evidence. Length-valued displacement uses the distinct Displacement contract.
- An unknown source texture behavior produces explicit unsupported/loss evidence until a complete
  typed descriptor is admitted; metadata-only preservation fails the contract.
- Every texture, image, sampler, and binding reference is range-validated and resource-bounded.
- Ordered binding fixtures preserve source order and reject multiple bindings for a role whose
  represented contract has no layer semantics.
- Metallic-roughness versus separate-role conflicts fail; opacity fixtures prove the exact
  material-factor, active color-alpha, texture-sample, and strength composition.
- Pivot/origin/order variants normalize to the canonical UV formula or produce explicit
  unsupported/loss evidence; none is interpreted with Assimp's or a backend's implicit pivot.

The single core-owned encoder retains these material semantics in the draft-v1 snapshot.
[ADR 0026](0026-validation-snapshot-and-fuzz-gates.md#snapshot-schema-lifecycle) defines its exact
source-closure and vector-set identity; draft evidence establishes no compatibility freeze.
