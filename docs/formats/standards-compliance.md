# Standards compliance and gaps

This is a living matrix for the `0.1.0` candidate at Wave E3. It describes the built-in
profiles and links to the tests or implementation behind each claim. A supported row covers
the behavior named in its cells. Upstream specifications define the full contract. Import
uses Lenient mode by default. Strict import rejects recoverable deviations. Export loss
policy is independent. Both import modes enforce structural checks and resource limits.
[Feature and writer overview](support-matrix.md) · [Maturity and evidence policy][maturity]

`Planned E4` through `Planned E7` track work for the named wave. `Out of profile` means the
current loader or writer excludes the behavior. `Not Planned (P2/Draft)` records an upstream
item outside the release scope. An em dash means there is no native implementation for that
stage, or that the stage does not apply. `InvalidData` is an import error kind. Quoted
diagnostic codes refer to the mode and stage named in their cell.

## glTF 2.0 core

The core profile uses `format-gltf` for import, `export-gltf` for output, and `eval` for
pose and pointer sampling. The gltf-rs differential suite compares selected streams and
scene selection against gltf-rs 1.4.1. [Core specification][gltf-spec] · [Differential suite][gltf-differential]

| Standard / Clause / Extension | Import | IR / Eval / Postprocess | Export | Strict / Lenient Behavior & Diagnostic Code | Evidence (Test / Oracle) | Gap / Priority |
| --- | --- | --- | --- | --- | --- | --- |
| JSON, GLB and scenes | JSON and GLB 2.0, default or selected scene | Stores the selected scene, provenance and authored extras | GLB, embedded `.gltf` or `.gltf` with sidecars | Strict requires the GLB BIN chunk in the proper position. Lenient selects scene zero when several scenes lack a default and diagnoses recoverable padding. | [GLB compatibility][gltf-compat], [selected scene][gltf-selection], [storage round trip][gltf-export] | Supported profile |
| Buffers, buffer views and accessors | GLB chunk, data URI or relative file. Dense, interleaved, normalized and implicit-zero accessors | Typed attributes and explicit index streams | Packed accessors and aligned buffer views | Both check bounds. Recoverable stale accessor extrema use `gltf-accessor-bounds`. | [Normalization oracle][gltf-normalization], [layout and storage][gltf-export] | Supported profile |
| Sparse accessors | Sparse overrides on dense or implicit-zero bases | Resolved attributes and sparse morph deltas | Sparse morph deltas, packed ordinary attributes | Both check index order and bounds. | [Sparse and interleaved oracle][gltf-selection], [sparse morph round trip][gltf-export] | Supported profile |
| Mesh primitives | All seven glTF modes, indexed or nonindexed | Topology and attribute domains | Writes glTF modes and lowers scene polygons to triangles | Import enforces accessor and index bounds. Export reports unrepresentable scene data as a loss. | [Import mesh cases][gltf-mesh], [polygon export][gltf-export] | Supported profile |
| PBR metallic-roughness, textures and samplers | Factors, texture roles and PNG/JPEG image payloads | Typed factors, channel bindings, sampler and alpha modes | Factors and supported bindings, embedded or external images | Bad image sources can use a valid fallback in Lenient mode. Export diagnoses missing UVs with `gltf.material_uv`. | [Material import][gltf-material-import], [material round trip][gltf-export] | Supported profile |
| Node hierarchy, TRS and matrices | Retains hierarchy and authored TRS or matrices | World transforms and scoped scene IDs | TRS or representable affine matrices | Both reject cycles and shared children. Strict rejects source shear. Lenient retains it. | [Scene projection][gltf-scene], [matrix round trip and loss][gltf-export] | Supported profile |
| Skins | Joint palette, inverse binds and influence sets | CPU skinning and world-space bounds | Joint sets and inverse binds | Both reject out-of-closure joints. Lenient repairs eligible weight sums with `gltf-skin-weight-rounding`. | [Khronos SimpleSkin oracle][gltf-samples], [skin and morph round trip][gltf-export] | Supported profile |
| Morph targets | Position, normal and tangent deltas, plus default and animated weights | Dense and sparse relative deltas and evaluated weights | Dense and sparse deltas | Lenient skips optional custom morph attributes with `gltf-morph-custom`. | [Khronos morph oracle][gltf-samples], [sparse skin and morph round trip][gltf-export] | Supported profile |
| Cameras | Perspective and orthographic cameras | Typed projection, clip values and local axes | Supported projections | Export reports an unrepresentable camera or light basis as `gltf.optics_basis`. | [Camera selection][gltf-scene], [optics round trip][gltf-export] | Supported profile |
| Animation `LINEAR`, `STEP`, `CUBICSPLINE` | TRS and morph weights, including cubic derivatives | Samples typed channels in seconds | Writes supported modes and targets | Strict rejects quaternion values outside tolerance. Lenient normalizes eligible keys with `gltf-animation-rotation`. | [Cubic import][gltf-scene], [runtime sampling][eval-animation], [cubic round trip][gltf-export] | Supported profile |

## glTF extensions

The inventory follows the pinned Khronos registry at `da88a3bbbe16`. It includes every entry
in the ratified, in-progress extension, and multi-vendor sections, the archived `KHR_*`
entries, and the separately published `KHR_meshopt_compression` release candidate.
The unrelated vendor-specific list is outside this audit. `KHR_interactivity` is ratified
at this revision. `KHR_materials_diffuse_transmission` is a release candidate.
[Pinned registry][gltf-registry] · [Pinned Khronos extension directory][gltf-extensions]

“Extension policy” in a row means that an unrecognized required extension fails with
`InvalidData` in both modes. An unrecognized optional extension fails in Strict. Lenient
emits `gltf-extension` and retains raw JSON where the host retains metadata. The writer can
report unhandled metadata as `gltf.extension_metadata` or `gltf.appearance_extension`, with
Strict rejecting the loss. Registered custom handlers can supply their own mappings.
[Handling tests][gltf-compat] · [Custom hooks][gltf-custom-import] · [Export loss tests][gltf-losses]

| Standard / Clause / Extension | Import | IR / Eval / Postprocess | Export | Strict / Lenient Behavior & Diagnostic Code | Evidence (Test / Oracle) | Gap / Priority |
| --- | --- | --- | --- | --- | --- | --- |
| `KHR_animation_pointer` | Whole floating-point material, texture-transform, camera and punctual-light properties (including dispersion and diffuse transmission) | Typed paths and independent `evaluate_pointers_at` sampling | Supported targets | Unsupported optional targets can be omitted in Lenient with `gltf-animation-pointer`. Export loss uses `gltf.animation_pointer`. | [Import scope and types][gltf-pointer-import], [sampling][eval-animation], [pointer writer][gltf-pointer-export] | Supported subset |
| `KHR_draco_mesh_compression` | Optional `draco` decoder or configured custom decoder | Projected mesh attributes | Uncompressed, quantized or meshopt output from decoded geometry | Required Draco fails without a decoder. Optional Draco can use ordinary accessor fallback. Lenient stale extrema use `gltf-draco-accessor-bounds`. | [Extension integration][gltf-draco], [Google-derived cases][draco-decode] | Decode profile only |
| `KHR_gaussian_splatting` | Extension policy | — | — | Extension policy | [Pinned registry][gltf-registry] | Not Planned (P2/Draft) |
| `KHR_interactivity` | Extension policy | — | — | Extension policy | [Ratified specification](https://github.com/KhronosGroup/glTF/blob/da88a3bbbe168cc728eddf71fa5e1915cc2c0629/extensions/2.0/Khronos/KHR_interactivity/Specification.adoc) | Not Planned (P2/Draft) |
| `KHR_lights_punctual` | Directional, point and spot lights | Typed color, intensity, range and cones | Supported lights and placements | Strict checks extension placement. Export can report `gltf.optics_basis`. | [Legal hosts][gltf-compat], [light readback][gltf-export] | Supported profile |
| `KHR_materials_anisotropy` | Strength, rotation and texture | Typed factors, binding and rotation animation | Factors and compatible binding | Strict checks extension hosts and representability. | [Material import][gltf-material-import], [PBR and animated rotation round trips][gltf-export] | Supported profile |
| `KHR_materials_clearcoat` | Factor, roughness and coat textures | Typed lobe, including a separate normal binding | Factors and compatible bindings | Strict checks extension hosts and representability. | [Material import][gltf-material-import], [PBR round trip][gltf-export] | Supported profile |
| `KHR_materials_diffuse_transmission` | Factor, RGB color factor, alpha-channel transmission texture and sRGB color texture | Typed `DiffuseTransmissionFactors`, binding roles, `SceneFeature::DiffuseTransmission`, pointer sampling and material dedup | Factors and compatible bindings without synthesizing dummy specular transmission when paired with volume | Strict rejects out-of-range color factors. Lenient clamps with `gltf-diffuse-transmission-color-range`. | [Release candidate][gltf-diffuse], [Material import][gltf-material-import], [volume interaction][gltf-modern-materials], [pointer sampling][eval-animation] | Supported profile |
| `KHR_materials_dispersion` | Nonnegative finite dispersion strength | Typed `Material::dispersion`, `SceneFeature::Dispersion`, pointer sampling and material dedup | Writes dispersion factor | Both reject negative or non-finite values. | [Pinned registry][gltf-registry], [Material import][gltf-material-import], [dispersion export][gltf-modern-materials], [pointer sampling][eval-animation] | Supported profile |
| `KHR_materials_emissive_strength` | Factor | Typed emissive multiplier | Writes multiplier | Both check the factor range. | [Material range cases][gltf-material-import], [PBR round trip][gltf-export] | Supported profile |
| `KHR_materials_ior` | Factor | Typed IOR | Writes IOR | Strict checks declaration and host. | [Material import][gltf-material-import], [PBR round trip][gltf-export] | Supported profile |
| `KHR_materials_iridescence` | Factor, IOR, thickness range and textures | Typed factors and texture roles | Factors and compatible bindings | Strict checks extension hosts and representability. | [Material import][gltf-material-import], [PBR round trip][gltf-export] | Supported profile |
| `KHR_materials_retroreflection` | Extension policy | — | — | Extension policy | [Pinned registry][gltf-registry] | Not Planned (P2/Draft) |
| `KHR_materials_sheen` | Color, roughness and textures | Typed factors and roles | Factors and compatible bindings | Strict rejects out-of-range sheen colors. Lenient can clamp with `gltf-sheen-color-range`. | [Material range cases][gltf-material-import], [PBR round trip][gltf-export] | Supported profile |
| `KHR_materials_specular` | Strength, color and textures | Typed factors and roles | Factors and compatible bindings | Strict checks extension hosts and representability. | [Material import][gltf-material-import], [PBR round trip][gltf-export] | Supported profile |
| `KHR_materials_transmission` | Factor and texture | Typed factor and binding | Factor and compatible binding | Strict checks extension hosts and representability. | [Material import][gltf-material-import], [PBR round trip][gltf-export] | Supported profile |
| `KHR_materials_unlit` | Selects unlit shading | Typed unlit model | Writes the unlit declaration | Strict checks declaration and host. | [Material import][gltf-material-import], [unlit emission][gltf-material-export] | Supported profile |
| `KHR_materials_variants` | Root catalog and primitive mappings, including variant-only materials | Typed variant-to-material mapping | Writes surviving variants and mappings | Invalid and duplicate IDs are rejected. | [Variant import][gltf-variants], [variant round trip][gltf-export] | Supported profile |
| `KHR_materials_volume` | Thickness, attenuation and texture | Typed factors and binding | Factors and compatible binding | The writer includes `KHR_materials_transmission` only when `KHR_materials_diffuse_transmission` is absent. | [Material import][gltf-material-import], [volume output][gltf-material-export] | Supported profile |
| `KHR_mesh_quantization` | Normalized and unnormalized integer mesh attributes | Typed projected values | Opt-in quantized geometry | Strict export can reject precision loss. Lenient reports `gltf.quantization`. | [Quantized import][gltf-mesh], [compression round trips][gltf-compression] | Supported profile |
| `KHR_node_hoverability` | Extension policy | — | — | Extension policy | [Pinned registry][gltf-registry] | Not Planned (P2/Draft) |
| `KHR_node_selectability` | Extension policy | — | — | Extension policy | [Pinned registry][gltf-registry] | Not Planned (P2/Draft) |
| `KHR_node_visibility` | Extension policy | — | — | Extension policy | [Pinned registry][gltf-registry] | Not Planned (P2/Draft) |
| `KHR_texture_basisu` | Validates supported KTX2 framing and retains encoded bytes | Encoded resource and bindings | Embedded or external Basis KTX2 | Invalid required payloads fail. Lenient can select a usable fallback with `gltf-texture-source`. | [KTX2 import][gltf-material-import], [modern texture round trip][gltf-modern], [extension specification][gltf-basisu] | Supported container profile. See E2 codec rows below. |
| `KHR_texture_transform` | Per-binding UV transforms and UV-set overrides | Typed transform, pointer sampling and eligible UV baking | Writes representable binding transforms | Strict checks texture-info hosts. Unsupported binding or UV combinations can be export losses. | [Legal hosts][gltf-compat], [texture transform round trip][gltf-export] | Supported profile |
| `KHR_xmp_json_ld` | Root `packets` and all 7 reference hosts (`asset`, `scene`, `node`, `mesh`, `material`, `image`, `animation`) | Resolved JSON-LD packet metadata attached directly to owning entities (composition-safe) with budgeted fanout | Deduplicates packets into root `packets` and emits per-host references across all 7 valid hosts | Strict validates all document hosts, `@context` maps and valid host types. Lenient recovers with `gltf-xmp` / `gltf-extension-host`. Export warns `gltf.xmp_packet` on invalid packets. | [Pinned registry][gltf-registry], [XMP import][gltf-xmp-import], [XMP round trip][gltf-xmp-export] | Supported profile |
| `EXT_mesh_gpu_instancing` | TRS instance attributes | Placement batches, bounds and space remapping | Writes eligible TRS batches | Lenient can repair invalid rotations. Validated custom instance attributes can be omitted with a diagnostic. | [Instance import][gltf-instancing], [round trip][gltf-export] | Supported TRS profile |
| `EXT_meshopt_compression` | Built-in `meshopt` feature decodes supported attribute and index modes | Decoded buffer views share the import byte budget | Optional meshopt encoding | With codec disabled, required fails and optional needs a usable fallback. | [Meshopt import tests][gltf-meshopt], [strict meshopt round trip][gltf-compression] | Supported profile |
| `EXT_texture_webp` | Validates supported WebP framing and retains encoded bytes | Encoded resource and bindings | Embedded or external WebP. Codec produces lossless WebP. | Invalid required payloads fail. Lenient can select a usable fallback with `gltf-texture-source`. | [Modern texture round trip][gltf-modern], [codec tests][texture-targets] | Supported profile |
| `EXT_lights_ies` | Extension policy | — | — | Extension policy | [Multi-vendor entries][gltf-registry] | Not Planned (P2/Draft) |
| `EXT_lights_image_based` | Extension policy | — | — | Extension policy | [Multi-vendor entries][gltf-registry] | Not Planned (P2/Draft) |
| `EXT_mesh_manifold` | Extension policy | — | — | Extension policy | [Multi-vendor entries][gltf-registry] | Not Planned (P2/Draft) |
| `KHR_materials_pbrSpecularGlossiness` | Archived material workflow with core fallback when provided | Typed legacy specular-glossiness factors and bindings | Writes the authored workflow when representable | Import checks factors and texture bindings. | [Import and fallback tests][gltf-material-import], [workflow writer][gltf-material-writer], [archived entries][gltf-registry] | Supported legacy profile |
| `KHR_techniques_webgl` | Extension policy | — | — | Extension policy | [Archived entries][gltf-registry] | Not Planned (P2/Draft) |
| `KHR_xmp` | Extension policy | — | — | Extension policy | [Archived entries][gltf-registry] | Not Planned (P2/Draft). `KHR_xmp_json_ld` is supported instead. |
| `KHR_accessor_float64` | Extension policy | — | — | Extension policy | [Review draft](https://github.com/KhronosGroup/glTF/pull/2397) | Not Planned (P2/Draft) |
| `KHR_audio_emitter` | Extension policy | — | — | Extension policy | [Community draft](https://omigroup.github.io/gltf-extensions/KHR_audio_emitter/) | Not Planned (P2/Draft) |
| `KHR_audio_graph` | Extension policy | — | — | Extension policy | [Proposal](https://github.com/KhronosGroup/glTF/pull/2421) | Not Planned (P2/Draft) |
| `KHR_collision_shapes` | Extension policy | — | — | Extension policy | [Review draft](https://github.com/KhronosGroup/glTF/pull/2370) | Not Planned (P2/Draft) |
| `KHR_materials_subsurface` | Extension policy | — | — | Extension policy | [Initial draft](https://github.com/KhronosGroup/glTF/pull/1928) | Not Planned (P2/Draft) |
| `KHR_meshopt_compression` | Extension policy | — | — | Extension policy | [Release candidate](https://github.com/KhronosGroup/glTF/blob/da88a3bbbe168cc728eddf71fa5e1915cc2c0629/extensions/2.0/Khronos/KHR_meshopt_compression/README.md) | Not Planned (P2/Draft). Baozi reads and writes the `EXT` identifier. |
| `KHR_physics_rigid_bodies` | Extension policy | — | — | Extension policy | [Review draft](https://github.com/KhronosGroup/glTF/pull/2424) | Not Planned (P2/Draft) |
| `KHR_texture_procedurals` | Extension policy | — | — | Extension policy | [Initial draft](https://github.com/KhronosGroup/glTF/pull/2381) | Not Planned (P2/Draft) |
| `EXT_texture_procedurals_mx_1_39` | Extension policy | — | — | Extension policy | [Review draft](https://github.com/KhronosGroup/glTF/pull/2381) | Not Planned (P2/Draft) |
| `KHR_texture_video` | Extension policy | — | — | Extension policy | [Initial draft](https://github.com/KhronosGroup/glTF/pull/2285) | Not Planned (P2/Draft) |

## VRM 0.x and 1.0

`format-vrm` enables typed avatar, constraint and spring data for both VRM 0.x (`extensions.VRM`)
and VRM 1.0 (`VRMC_*`) through the glTF reader. `baozi-eval/vrm` enables both `VrmConstraints` and
real-time Verlet `VrmSpringBoneSolver`. The facade activates that evaluator feature when both
`format-vrm` and `eval` are selected. Rendering expressions, look-at and MToon shading remains the
consumer's responsibility. [VRM profile](gltf.md#vrm-0x-and-10) · [Facade feature definitions][facade]

| Standard / Clause / Extension | Import | IR / Eval / Postprocess | Export | Strict / Lenient Behavior & Diagnostic Code | Evidence (Test / Oracle) | Gap / Priority |
| --- | --- | --- | --- | --- | --- | --- |
| VRM 0.x `meta` | Attribution, spec-typo usage permissions (`*UssageName`), and `meta.texture` glTF texture-to-image thumbnail resolution | Typed `VrmMeta` (`VrmSpecVersion::V0`) with `ImageId` remapping | Native 0.x writer absent | Typed V0 data yields `gltf.vrm_version`; Lenient glTF export detaches into extras. Hybrid `VRM` + `VRMC_vrm` fails Strict and warns `gltf-vrm-hybrid` in Lenient. | [0.x specification][vrm0], [V0 import][vrm0-import], [V0 export loss test][gltf-losses] | Supported import profile |
| VRM 0.x `humanoid` | Bone-array mapping, `-1` sentinel skipping and VRM 0.x thumb-bone normalization | Typed `VrmHumanoid` with `NodeId` remapping | See V0 export row | Out-of-range nodes fail Strict and warn `gltf-vrm0` in Lenient. | [0.x specification][vrm0], [V0 import][vrm0-import] | Supported import profile |
| VRM 0.x `firstPerson` / look-at | `meshAnnotations` (`mesh -> NodeId` fanout), `firstPersonBoneOffset`, `lookAtTypeName` and degree maps | Typed `VrmFirstPerson` and `VrmLookAt` | See V0 export row | Out-of-range meshes or unknown flags fail Strict and warn `gltf-vrm0` in Lenient. | [0.x specification][vrm0], [V0 import][vrm0-import] | Supported import profile |
| VRM 0.x `blendShapeMaster` | Preset normalization (`joy->happy`, `a->aa`, etc.), `weight / 100`, `mesh -> NodeId` fanout, `materialValues` and `_MainTex_ST` UV conversion | Typed `VrmExpressions` with node/material ID remapping | See V0 export row | Invalid mesh/target/weight values fail Strict and recover with `gltf-vrm0` in Lenient. | [0.x specification][vrm0], [V0 import][vrm0-import] | Supported import profile |
| VRM 0.x `secondaryAnimation` | `stiffiness` (`stiffness` alias in Lenient), sphere `colliderGroups`, empty-group compaction and root-bone hierarchy chain expansion | Typed `VrmSpringBone` evaluated by `VrmSpringBoneSolver` | See V0 export row | Strict requires spec `stiffiness` and valid ranges; Lenient clamps with `gltf-vrm0`. | [0.x specification][vrm0], [V0 import][vrm0-import], [SpringBone solver][vrm-spring-eval] | Supported import and runtime solver profile |
| VRM 0.x `materialProperties` | `VRM/MToon`, `VRM/Unlit*`, and `VRM_USE_GLTFSHADER` applied before texture ID compaction | Typed `ToonFactors`, MToon texture bindings (`Swizzle::GREEN`/`BLUE`) and canonical `VRMC_materials_mtoon` metadata | MToon materials export cleanly via `VRMC_materials_mtoon` | Out-of-range texture indices fail Strict and warn `gltf-vrm0-material` in Lenient. | [0.x specification][vrm0], [MToon version comparison][vrm-mtoon-versions], [V0 import][vrm0-import] | Supported import profile |
| `VRMC_vrm` metadata and humanoid | Authored bones, avatar metadata and thumbnail | Typed bones and image IDs. Scene editing remaps IDs and drops the avatar if an authored required bone is removed. | Supported avatar profile with metadata and humanoid | Missing required scene references fail. Optional out-of-scene references can be diagnosed as `gltf.vrm_avatar_reference`. | [VRM 1.0 specification][vrm1], [avatar import][vrm-import], [remapping][vrm-core], [VRM round trip][gltf-export] | Supports partial authored humanoid maps |
| `VRMC_vrm` first-person, look-at and expressions | Mesh annotations, look-at settings, morph and material binds | Typed avatar entries. Arena remaps preserve surviving targets. | Writes supported entries with the exported IDs | Omitted entries can report `gltf.vrm_avatar_reference` on export. | [VRM 1.0 specification][vrm1], [avatar import][vrm-import], [material remapping][vrm-material-remap], [generated-node round trip][gltf-export] | Authored data profile |
| `VRMC_materials_mtoon` | MToon factors and texture slots | Typed toon material and binding roles | Supported MToon values and slots | Export diagnoses unsupported bindings or metadata as appearance losses. | [MToon specification][vrm-mtoon], [MToon import][vrm-import], [MToon emission][gltf-material-export] | Authored material profile |
| `VRMC_springBone` | Joints, collider groups and sphere/capsule colliders | Typed data, reference remapping, and real-time Verlet `VrmSpringBoneSolver` (gravity, stiffness, `center` inertia frame, sphere/capsule colliders, skin palette refresh) | Writes supported spring data | Required references outside the selected scene fail. Optional dropped chains can report `gltf.vrm_spring`. | [SpringBone specification][vrm-spring], [spring import][vrm-import], [typed remapping][vrm-core], [SpringBone solver][vrm-spring-eval], [VRM round trip][gltf-export] | Supported profile |
| `VRMC_node_constraint` | Roll, aim and rotation constraints | `VrmConstraints` evaluates in the authored basis. Typed IDs remap during scene edits. | Writes supported bindings | Dependency cycles fail. `gltf.vrm_constraint` covers dropped or unrepresentable bindings. | [Constraint specification][vrm-constraint], [constraint import][vrm-import], [pose tests][vrm-eval], [VRM round trip][gltf-export] | Supported constraint profile |

## OpenUSD runtime profile

The writer produces standalone USDA or Crate 0.8 layers and USDZ packages. It writes an
ordinary scene layer, so authored composition and shader graphs do not round-trip as source
opinions. The importer resolves a bounded LIVRPS subset before projecting the scene. The pinned
OpenUSD oracle checks particular skeletal and mesh fixtures.
[Runtime guide](usd.md) · [Profile decision][usd-adr] · [Pinned oracle][usd-oracle]

| Standard / Clause / Extension | Import | IR / Eval / Postprocess | Export | Strict / Lenient Behavior & Diagnostic Code | Evidence (Test / Oracle) | Gap / Priority |
| --- | --- | --- | --- | --- | --- | --- |
| USDA 1.0 | UTF-8 text layer | Typed layer values project to a scene | USDA 1.0 | Both enforce text syntax, value and byte bounds. | [Text decoding tests][usda-tests], [cross-encoding import][usd-tests], [writer readback][usd-export] | Supported profile |
| USDC Crate 0.8.0 | Bootstrap, tables and supported typed values | Bounded layer decoding and scene projection | Writes Crate 0.8.0 | Both reject malformed sections and out-of-range values. | [Crate tests][usdc-tests], [writer readback][usd-export], [pinned oracle][usd-oracle] | Supported profile |
| USDC Crate 0.9.0 | Reads the 0.9 container and scalar and array `SdfTimeCode` | Doubles and packed double arrays in the decoded layer | — | Both modes reject pre-version uses and malformed representations. Arbitrary sampled properties are subject to the runtime profile. | [Time-code tests][usdc-versions], [upstream Crate history][usd-crate] | Supported container profile |
| USDC Crate 0.10.0 | Reads scalar and array `SdfPathExpression` strings | Bounded decoding of expression text | — | Both modes reject invalid string indices and value representations. | [Expression tests][usdc-versions], [upstream Crate history][usd-crate] | Expression evaluation is outside the runtime profile |
| USDC Crate 0.11.0 | Reads bounded `SdfRelocates` path pairs | Decodes mapping data for diagnostics | — | Both modes reject malformed mappings. Authored relocation reports `usd.composition`. | [Relocates decoding tests][usdc-versions], [diagnostic tests][usd-compose] | Supported container profile |
| USDC Crate 0.12–0.14 | Rejected by version check | — | — | `InvalidData` in both modes at the container boundary. | [Version checks][usdc-versions], [upstream Crate history][usd-crate] | Out of profile, including `TsSpline` and `VtArrayEdit` |
| USDZ | Stored, 64-byte-aligned package with a USDA or USDC root | Package-confined dependency resolution | Aligned package with Crate 0.8 root and supported textures | Both reject compressed, misaligned or escaping members. | [Package tests][usdz-tests], [writer readback][usd-export], [package specification][usdz-spec] | Supported profile |
| LIVRPS `subLayers` | Ordered layer stacks | Local opinions merge strongest-first | Writes the composed scene | Conflicting explicit time-code rates use `usd.composition`. Cycles and limits fail in both modes. | [Composition tests][usd-compose], [upstream composition][usd-composition] | Bounded static profile |
| LIVRPS `inherits` | Composes class and prim opinions at inherit strength | Global class overrides can contribute to referencing prims | Writes the composed scene | Unresolved targets use `usd.composition`. | [Composition tests][usd-compose] | Bounded static profile |
| LIVRPS `variantSets` | Multiple and nested sets, with stronger selections over weaker definitions | Selected opinions and child prims enter the composed namespace | Writes the composed scene | Both modes validate authored branch structure and bound expansion. | [USDA parser tests][usda-tests], [Crate parser tests][usdc-tests], [composition tests][usd-compose] | Static selections |
| LIVRPS `references` | Multiple internal and external targets with explicit, prepend, add, append, delete and reorder edits | Composed prims, descendant overrides and declaring-layer asset anchoring | Writes the composed scene | Missing targets and recoverable sidecar failures use `usd.reference`. Cycles and limits fail in both modes. | [Composition tests][usd-compose], [asset namespace tests][usd-tests] | Bounded static profile |
| LIVRPS `payload` | Eagerly composes payload arcs and list edits | Projects composed payload content | Writes the composed scene | Non-identity time mapping uses `usd.composition`. | [Composition tests][usd-compose], [Crate payload tests][usdc-tests] | Eager loading |
| LIVRPS `specializes` | Composes class and prim opinions at specialize strength | Fills weaker opinions in the composed prim | Writes the composed scene | Unresolved targets use `usd.composition`. | [Composition tests][usd-compose] | Bounded static profile |
| `over` opinions | Merges authored overrides and referenced children | An undefined standalone override produces no runtime node | Writes the composed scene | Dangling overrides are inactive in both modes. | [Composition tests][usd-compose] | Bounded static profile |
| `relocates` | Recognizes authored mapping | — | — | Strict rejects and Lenient reports `usd.composition`. | [Composition tests][usd-compose], [Crate decoding tests][usdc-versions] | Namespace relocation is outside the profile |
| Value clips | Recognizes authored clip metadata | — | — | Strict rejects and Lenient reports `usd.composition`. | [Composition tests][usd-compose], [upstream value clips][usd-clips] | Out of profile |
| Non-identity `LayerOffset` | Recognizes offsets on sublayers, references and payloads | — | — | Strict rejects and Lenient skips the arc with `usd.composition`. | [Composition tests][usd-compose] | Out of profile |
| `UsdGeomMesh` | Polygons, winding, primvars and holes | Attribute domains and typed topology | Polygon meshes with selected primvars | Strict rejects subdivision outside the profile. Lenient uses the control cage with `usd.subdivision`. | [Mesh and primvar tests][usd-mesh], [cross-encoding readback][usd-export] | Supported polygon profile |
| `GeomSubset` | Material subsets and mapped face data | Splits material primitives and retains relevant attributes | Writes material subsets | Unsupported subsets use `usd.geom_subset`. | [Subset cases][usd-mesh], [subset readback][usd-export] | Supported material subset profile |
| `PointInstancer` | Static transforms, shared prototypes and `invisibleIds` | Placement batches, mask and affine transforms | GLB can encode eligible TRS batches. No native `PointInstancer` authoring. | Unsupported instancer features use `usd.point_instancer`. Native writer reports `usd.instancing` for a placement batch. | [Instancer tests][usd-instancing], [OpenUSD oracle notes][usd-oracle] | Static subset |
| Implicit `Cube`, `Sphere`, `Cylinder`, `Cylinder_1`, `Cone`, `Capsule`, `Capsule_1` | Bounded triangle tessellation with schema defaults and axis, radius and height opinions | Normals, UVs, display attributes, material binding and static instancer prototypes | Ordinary triangulated geometry | Animated dimensions use `usd.mesh_time_samples`. Geometry and byte quotas apply in both modes. | [Geometry tests][usd-implicit], [upstream schemas][usd-geom-spec] | Static dimensions |
| `UsdShade`, `UsdPreviewSurface` | Supported shader graphs, bindings and texture channels | Typed shading and texture roles | Writes supported Preview Surface networks | Unsupported operations report material or texture diagnostics, including `usd.material_connection`. | [Material graph tests][usd-material], [writer readback][usd-export], [upstream shader specification][usd-preview] | Supported network subset |
| MaterialX | Selected Standard Surface and Preview Surface graphs | Projects supported nodes to material and texture factors | Can express some results in Preview Surface | Unsupported operations include `usd.materialx_node` and `usd.materialx_normal`. | [MaterialX tests][usd-materialx], [MaterialX specification][materialx-spec] | Supported projection subset |
| `UsdSkel` and `BlendShape` | Linear skinning, TRS animation and dense/sparse morphs | CPU deformation, motion and bounds | Skinning, morphs and one supported timeline | Unsupported skinning methods use `usd.skel_method`. In-betweens use `usd.skel_blend_shape_inbetweens`. | [Blend shape tests][usd-blend], [pinned skeletal oracle][usd-oracle], [deformation readback][usd-export] | Supported subset |
| `UsdGeomCamera` | Perspective and orthographic projections | Typed optics | Writes supported projections | Unrepresentable projection features use `usd.camera_projection`. | [Camera cases][usd-visual], [writer readback][usd-export] | Supported subset |
| `UsdLux` | Distant, point and rectangular emitters in the runtime profile | Typed directional, point and area lights | Writes supported light shapes | Lenient approximates finite sphere or disk emitters and nonzero distant-light angle with `usd.light_shape`. Strict rejects the loss. | [Visual defaults tests][usd-visual], [light writer][usd-lights-export] | Supported subset |

## FBX 7.1–7.7

The pinned ufbx oracle compares world-space polygon corners for selected static meshes,
pivots and animated skinning. Material and animation rows also cite Baozi tests or source for
the exact behavior. [FBX guide](fbx.md) · [Oracle scope and pin][fbx-oracle] · [Oracle test][fbx-conformance]

| Standard / Clause / Extension | Import | IR / Eval / Postprocess | Export | Strict / Lenient Behavior & Diagnostic Code | Evidence (Test / Oracle) | Gap / Priority |
| --- | --- | --- | --- | --- | --- | --- |
| Binary and ASCII 7.1–7.7 | Binary 32/64-bit record layouts and zlib property arrays, or ASCII text | F64 positions and typed scene projection | No FBX writer | Both reject invalid version, records and range violations. | [Binary versions][fbx-binary], [ASCII versions][fbx-ascii] | Supported profile |
| FBX 6.x | Rejected by the version check | — | — | `InvalidData` for unsupported versions on direct import. | [Binary versions][fbx-binary], [ASCII versions][fbx-ascii], [upstream ufbx scope][ufbx] | Out of profile. Legacy `Takes` and `KFCurve` are P2. |
| Geometry and `LayerElement*` | Polygons, material splits, supported normals, tangents, UVs, colors and smoothing | Vertex and corner attribute domains | Representable geometry can convert to other writers | Unsupported layer mappings can be diagnosed and skipped. Bad control-point indices fail in both modes. | [Geometry tests][fbx-geometry], [world-space oracle][fbx-conformance] | Supported profile |
| Transform pivots and `InheritType` | Local and geometric pivots, static `RrSs`, `RSrs` and `Rrs`, translation-only animation under a static scale, and uniform-scale `Rrs` / `segmentScaleCompensate` | TRS anchors and bounded reciprocal scale tracks | Representable transforms and animation can convert to GLB | Animated anisotropic compensation and noninvertible scale tracks use `fbx.animated_inheritance`. | [Hierarchy tests][fbx-hierarchy], [scale animation tests][fbx-scale], [uniform-scale oracle][fbx-scale-oracle], [pivot oracle][fbx-conformance] | Bounded transform profile |
| Lambert and Phong | Reads common factors, textures and sidecars | Typed legacy factors and binding roles | Other writers apply their material loss rules | Unrecognized shaders use `fbx.material_shader`. | [Legacy material tests][fbx-materials] | Supported profile |
| Blender Principled | Recognizes supported Blender Phong properties and texture roles | Projects to available PBR factors | Representable values can convert to GLB | Unsupported consumed maps can follow mode-dependent loss handling. | [Blender material tests][fbx-materials] | Supported subset |
| 3ds Max Physical, PBR, glTF and OpenPBR shaders | Detects supported profiles from FBX class IDs | Typed PBR factors, maps and profile controls | Representable factors and maps can convert to GLB | Unknown shaders use `fbx.material_shader`. | [Shader profile tests][fbx-material-profiles], [material oracle][fbx-material-oracle] | Supported subset |
| Arnold Standard Surface | Reads recognized shader implementation and binding table semantics | Projects supported lobes to PBR factors and texture roles | Other writers apply their material loss rules | Non-grayscale opacity uses `fbx.material_opacity`. Unsupported authored lobes use `fbx.material_lobe`. | [Shader profile tests][fbx-material-profiles], [material oracle][fbx-material-oracle] | Supported subset |
| Maya StingrayPBS | Reads supported SFX implementation, map toggles and PBR parameters | Enabled bound maps replace their scalar or color factor | Representable factors and maps can convert to GLB | Environment and BRDF lookup slots leave material import available in both modes. | [Shader profile tests][fbx-material-profiles], [material oracle][fbx-material-oracle] | Direct material appearance |
| Skin `Normalize` and `TotalOne` | Weights and link transforms, plus the `TotalOne` remainder | Linear weights and per-mesh remainder joint where needed | Linear skin can convert to GLB and OpenUSD | Unsupported cluster combinations are diagnosed. Out-of-range sums can use `fbx.skin_total_one`. | [Deformer tests][fbx-deform], [skinned oracle][fbx-conformance] | Supported linear profile |
| Skin `Additive` | Pure Additive clusters without `AssociateModel`, with bounded per-vertex sums | Linear influences and a TotalOne-style remainder joint | Representable linear skin can convert to GLB and OpenUSD | Unsupported additive clusters use `fbx.skin_additive`. | [Deformer tests][fbx-deform] | Limited linear profile |
| `DualQuaternion` skinning | Outside the linear skin profile | — | — | Unsupported skinning methods use `fbx.skinning_type`. | [Skin method check][fbx-skin], [upstream ufbx scope][ufbx] | Out of profile |
| `BlendShape` and in-betweens | Sparse offsets and monotonic in-between thresholds | Canonical targets with piecewise-linear basis weights and additional threshold keys | OpenUSD accepts independent weight channels. GLB accepts grouped channels. | Unsupported thresholds use `fbx.blend_inbetween`. Lenient retains the primary shape when available. | [Blend tests][fbx-deform], [Animated basis tests][fbx-deform-animation] | Supported subset |
| Animation `Mute` / `Solo` and accumulation | Filters muted and non-solo layers and reads animated layer weights | Quaternion rotation, scale accumulation and sampled animation channels | Representable channels can convert to GLB | Unsupported combinations use `fbx.animation_channel` or `fbx.animation_binding`. | [Layer tests][fbx-animation-layers], [layer implementation][fbx-layer-impl] | Bounded layer projection |
| Step, linear and cubic animation | Step, linear and representable cubic tracks | Samples clips in seconds with ordered Euler input where needed | Writes targets and interpolation the destination can express | Unrepresentable channel combinations can use `fbx.animation_channel`. | [Curve and pivot tests][fbx-animation], [sampled pivot oracle][fbx-conformance] | Supported subset |
| Weighted cubic and pre/post extrapolation | Weighted cubic timing and Linear, Cycle and Mirror extrapolation inside the clip interval | Bounded curve projection with adaptive samples | Representable channels can convert to GLB | Unrepresentable segments follow the animation loss policy. | [Curve tests][fbx-curve-tests], [curve checks][fbx-curves] | Clip-bounded projection |

## Other formats and texture standards

The E2 codec rows describe the library API and the encoded data it writes. The CLI table
lists the separate defaults for `convert`. The existing texture oracle covers earlier
uncompressed UASTC fixtures. E2 Zstd output has its own codec and Baozi readback cases.
[CLI defaults](support-matrix.md#e2-texture-delivery) · [Earlier texture oracle][texture-oracle]

| Standard / Clause / Extension | Import | IR / Eval / Postprocess | Export | Strict / Lenient Behavior & Diagnostic Code | Evidence (Test / Oracle) | Gap / Priority |
| --- | --- | --- | --- | --- | --- | --- |
| COLLADA 1.4 / 1.5 document and geometry | `.dae` 1.4.0, 1.4.1 or 1.5.0, local node instances and indexed geometry | F64 positions, corner attributes and authored transform stacks | No COLLADA writer | Both reject DTDs and duplicate IDs. Unsupported holes can be skipped in Lenient with `collada.polygon_holes`. | [Khronos specification index][collada-spec], [document tests][collada-document], [geometry tests][collada-geometry] | Supported runtime profile |
| COLLADA appearance and animation | `profile_COMMON`, skinning, position morphs and supported scoped animation | Typed materials, joints, morphs and sampled channels | Other writers convert the supported scene subset | Unrepresentable weighted or mixed tracks can report `collada.animation_curve` or `collada.animation_projection`. | [Controller tests][collada-controllers], [animation tests][collada-animation], [consumer tests][collada-conformance] | Supported subset |
| 3MF Core | OPC package, shared indexed triangle objects, build transforms and units | F64 geometry, local placements and base materials | Native self-contained package | Lenient can recover package paths or content types with `3mf.missing_start_part` or `3mf.content_type_mismatch`. | [Core specification][3mf-core], [package tests][3mf-import], [native writer readback][3mf-export] | Scene interchange profile |
| 3MF Materials | Base materials, color groups and textured UVs with PNG/JPEG | Corner color and UV domains, shared encoded images | Writes supported native appearance | Unsupported properties can use `3mf.unsupported_property`. The writer reports layered property loss as `3mf.property_layers`. | [Materials specification][3mf-materials], [corner-domain tests][3mf-import], [appearance readback][3mf-export] | Supported subset |
| 3MF Production | Resolves multi-part objects reached from the build | Part-scoped IDs project to shared scene geometry | Native output writes its objects in one model part | Both enforce package confinement, cycles and expanded node limits. | [Production specification][3mf-production], [multi-part tests][3mf-import], [shared geometry readback][3mf-export] | Assembly projection only. Production UUIDs and authored part layout are outside the profile. |
| Draco 2.2 mesh bitstream | Optional built-in decoder, including the supported strip/list and attribute modes | Decoded geometry, with separately bounded work and output | — | Both enforce advertised layout and limits. See the glTF extension row for fallback behavior. | [Google Draco][draco-spec], [decoder parity][draco-decode], [resource accounting][draco-limits] | Mesh decode profile only |
| KTX2 UASTC LDR 4×4, no supercompression | glTF reader validates framing and retains encoded bytes | `TextureTranscoder::ktx2_uastc()` encodes blocks with optional mipmaps | glTF/GLB carries encoded KTX2 via `KHR_texture_basisu` | The codec enforces its size and byte limits independently of import mode. | [KTX2 specification][ktx2-spec], [KTX2 framing tests][ktx2-tests], [modern texture readback][gltf-modern] | Supported. Library default when selecting UASTC. |
| KTX2 UASTC + Zstd, scheme `2` | glTF reader checks the descriptor and compressed level layout | `TextureTranscoder::ktx2_uastc_zstd()` writes Zstd frames per level using `ruzstd` `Fastest` | glTF/GLB carries encoded KTX2 via `KHR_texture_basisu` | Codec bounds output and checks cancellation. Import checks required framing in both modes. | [Basis specification][gltf-basisu], [mip inflation test][ktx2-zstd-test], [CLI KTX2 readback test][cli-ktx2-test] | E2. Khronos validator evidence for generated Zstd output is pending. |
| KTX2 ETC1S / BasisLZ | Validates supported KTX2 framing and retains encoded bytes | Encoded passthrough | Can carry a valid encoded payload via `KHR_texture_basisu` | Malformed framing or an unsupported required payload fails. | [Basis specification][gltf-basisu], [ETC1S and Zstd framing cases][gltf-material-import] | No ETC1S encoder in E2 |
| JPEG and PNG | glTF and other readers can retain supported encoded images | `TextureTranscoder::jpeg()` encodes opaque color. PNG uses RGB for opaque output and RGBA when alpha is present. | JPEG and PNG are core glTF image types, also usable by supporting writers | Explicit JPEG rejects nonopaque or non-color inputs. Encoding observes byte ceilings. | [glTF image requirements][gltf-spec], [JPEG codec test][jpeg-test], [CLI JPEG and readback tests][cli-textures] | E2 JPEG quality defaults to 85. Library clamps to `1..=100`. |
| Web texture routing and raster downscaling | Source dimensions can be checked before passthrough | `web()` chooses JPEG for opaque color and lossless WebP for other usage. A size cap filters in linear light for sRGB, weights RGB by alpha for opacity maps, and renormalizes normals. | Writers can carry the corresponding compatible formats | Mixed-use resizing fails. The codec checks the live source and target pixel allocation. | [Web routing test][web-routing-test], [resize and codec tests][texture-targets], [opacity classification tests][transcode-tests], [CLI Web preset tests][cli-textures] | E2. Independent of the CLI preset. |
| BVH hierarchy and motion | Reads joint offsets, end sites, 3/6-channel layouts, frames and frame time | Local translation and six intrinsic Euler orders, sampled in seconds | GLB and USDZ lower linear Euler motion to quaternions | Recovery uses `bvh.duplicate_joint_name`, `bvh.invalid_frame_time`, and `bvh.truncated_frames`. Simultaneous multi-axis conversion reports `gltf.animation_euler` or `usd.animation_euler`. | [Format reference][bvh-spec], [Importer tests][bvh-tests], [Motion readback][robotics-roundtrip] | Bounded motion profile |
| URDF | Link/joint tree, visual and collision geometry, common materials and `package://` references | `+Z` up, meters, static mesh placements and structured kinematics and inertial metadata | Static geometry converts to GLB and USDZ | Cyclic trees and denied paths fail in both modes. `urdf.mesh_format` reports an unavailable nested mesh format. | [ROS reference parser][urdf-spec], [Importer tests][urdf-tests], [Geometry readback][robotics-roundtrip] | Runtime visualization and authored kinematics |
| MJCF | Bounded XML includes, compiler orientation and directory settings, geom defaults and file assets | `+Z` up, meters, body and joint metadata, tessellated geoms, cameras and lights | Static geometry converts to GLB and USDZ | Both modes enforce include and asset limits. `mjcf.mesh_format` reports the proprietary `.msh` profile or unavailable mesh reader. | [MuJoCo XML reference][mjcf-spec], [Importer tests][mjcf-tests], [Geometry readback][robotics-roundtrip] | Runtime visualization profile |
| OBJ / MTL | Polygons, lines, points, relative indices, smoothing and common material/texture directives | Independent corner streams and typed material roles | OBJ, with MTL and image sidecars when the output sink supports them | Lenient can repair partial normal or UV channels with `obj.partial_normal_channel` or `obj.partial_texcoord_channel`. | [Wavefront reference][obj-spec], [OBJ parser tests][obj-tests], [MTL tests][mtl-tests], [writer round trip][mesh-export] | Supported profile |
| PLY 1.0 | ASCII and both binary byte orders, supported polygons and scalar properties | F64 coordinates, vertex/face attributes and corner UVs | ASCII or binary little-endian | Lenient can skip unsupported declared elements with `ply.element_ignored`. Strict has an explicit opt-in for this behavior. | [PLY reference][ply-spec], [parser cases][ply-tests], [writer round trip][mesh-export] | Supported profile |
| STL | ASCII and binary triangles with facet normals and supported color conventions | Unindexed triangles and face-domain data | ASCII and binary F32 facets | Lenient reports trailing bytes with `stl-padding`. Export reports unrepresentable precision or unsupported topology. | [STL format reference][stl-spec], [parser cases][stl-tests], [writer round trip][mesh-export] | Supported triangle profile |

The Zstd framing test checks that compressed mip levels are contiguous after the data format
descriptor, that the global supercompression data fields are zero, and that each level inflates
to the original UASTC blocks. This is separate from decoding Basis pixels or qualifying files
with an independent validator. [Zstd framing test][ktx2-zstd-test]

## Planned audit work

- E3 — Replace the glTF PBR and XMP placeholders with import, evaluation and writer evidence. Add VRM 0.x conversion and SpringBone solver cases.
- E4 — Recheck the Crate versions, implicit schemas and composition rows. Record mode behavior for the remaining unsupported opinions.
- E5 — Record exact DCC material and animation/deformer cases. Scope each ufbx parity claim to its fixture and observed property.
- E7 — Audit the supported claims, diagnostics, registry inventory and comparison sources. Add evidence for normalization and library pose baking.

[maturity]: ../adr/0011-format-support-tiers-and-compatibility-charter.md
[facade]: ../../crates/baozi/Cargo.toml
[gltf-spec]: https://registry.khronos.org/glTF/specs/2.0/glTF-2.0.html
[gltf-registry]: https://github.com/KhronosGroup/glTF/blob/da88a3bbbe168cc728eddf71fa5e1915cc2c0629/extensions/README.md
[gltf-extensions]: https://github.com/KhronosGroup/glTF/tree/da88a3bbbe168cc728eddf71fa5e1915cc2c0629/extensions/2.0/Khronos
[gltf-diffuse]: https://github.com/KhronosGroup/glTF/blob/da88a3bbbe168cc728eddf71fa5e1915cc2c0629/extensions/2.0/Khronos/KHR_materials_diffuse_transmission/README.md
[gltf-basisu]: https://github.com/KhronosGroup/glTF/blob/da88a3bbbe168cc728eddf71fa5e1915cc2c0629/extensions/2.0/Khronos/KHR_texture_basisu/README.md
[gltf-differential]: ../../tools/consumers/gltf-conformance/README.md
[gltf-normalization]: ../../tools/consumers/gltf-conformance/tests/differential/normalization.rs
[gltf-selection]: ../../tools/consumers/gltf-conformance/tests/differential/selection.rs
[gltf-samples]: ../../tools/consumers/gltf-conformance/tests/differential/khronos.rs
[gltf-compat]: ../../crates/baozi-format-gltf/tests/gltf/compatibility.rs
[gltf-mesh]: ../../crates/baozi-format-gltf/tests/gltf/mesh.rs
[gltf-scene]: ../../crates/baozi-format-gltf/tests/gltf/scene.rs
[gltf-material-import]: ../../crates/baozi-format-gltf/tests/gltf/materials.rs
[gltf-material-export]: ../../crates/baozi-export-gltf/src/appearance/tests.rs
[gltf-modern-materials]: ../../crates/baozi-export-gltf/tests/gltf_modern_materials.rs
[gltf-material-writer]: ../../crates/baozi-export-gltf/src/appearance/material.rs
[gltf-custom-import]: ../../crates/baozi-format-gltf/tests/extensions.rs
[gltf-pointer-import]: ../../crates/baozi-format-gltf/tests/animation_pointer.rs
[gltf-pointer-export]: ../../crates/baozi-export-gltf/tests/gltf_animation_pointer.rs
[gltf-draco]: ../../crates/baozi-format-gltf/tests/draco.rs
[gltf-variants]: ../../crates/baozi-format-gltf/tests/variants.rs
[gltf-instancing]: ../../crates/baozi-format-gltf/tests/instancing.rs
[gltf-meshopt]: ../../crates/baozi-format-gltf/tests/meshopt.rs
[gltf-export]: ../../crates/baozi/tests/gltf_export.rs
[gltf-losses]: ../../crates/baozi/tests/gltf_export_losses.rs
[gltf-modern]: ../../crates/baozi/tests/gltf_modern_textures.rs
[gltf-compression]: ../../crates/baozi/tests/gltf_compression.rs
[gltf-xmp-import]: ../../crates/baozi-format-gltf/tests/xmp.rs
[gltf-xmp-export]: ../../crates/baozi/tests/gltf_xmp.rs
[eval-animation]: ../../crates/baozi-eval/tests/animation.rs
[vrm0]: https://github.com/vrm-c/vrm-specification/blob/94e82dd346fa6cf0337c4421728640e5252dd38e/specification/0.0/README.md
[vrm1]: https://github.com/vrm-c/vrm-specification/blob/94e82dd346fa6cf0337c4421728640e5252dd38e/specification/VRMC_vrm-1.0/README.md
[vrm-mtoon]: https://github.com/vrm-c/vrm-specification/blob/94e82dd346fa6cf0337c4421728640e5252dd38e/specification/VRMC_materials_mtoon-1.0/README.md
[vrm-mtoon-versions]: https://github.com/vrm-c/vrm-specification/blob/94e82dd346fa6cf0337c4421728640e5252dd38e/specification/VRMC_materials_mtoon-1.0/MToon_comparision.md
[vrm-spring]: https://github.com/vrm-c/vrm-specification/blob/94e82dd346fa6cf0337c4421728640e5252dd38e/specification/VRMC_springBone-1.0/README.md
[vrm-constraint]: https://github.com/vrm-c/vrm-specification/blob/94e82dd346fa6cf0337c4421728640e5252dd38e/specification/VRMC_node_constraint-1.0/README.md
[vrm-import]: ../../crates/baozi-format-gltf/tests/vrm.rs
[vrm0-import]: ../../crates/baozi-format-gltf/tests/vrm/v0.rs
[vrm-core]: ../../crates/baozi-core/tests/vrm.rs
[vrm-eval]: ../../crates/baozi-eval/tests/constraints.rs
[vrm-spring-eval]: ../../crates/baozi-eval/tests/spring_bone.rs
[vrm-material-remap]: ../../crates/baozi-postprocess/tests/postprocess/appearance_optimization.rs
[usd-adr]: ../adr/0051-usd-runtime-profile.md
[usd-oracle]: ../testing/usd-oracle.md
[usd-crate]: https://github.com/PixarAnimationStudios/OpenUSD/blob/363a7c8da8d1937072a5f0989e91faf72eb1fa76/pxr/usd/sdf/crateFile.cpp
[usdz-spec]: https://openusd.org/release/spec_usdz.html
[usd-composition]: https://openusd.org/release/glossary.html#usdglossary-compositionarcs
[usd-geom-spec]: https://github.com/PixarAnimationStudios/OpenUSD/blob/363a7c8da8d1937072a5f0989e91faf72eb1fa76/pxr/usd/usdGeom/schema.usda
[usd-preview]: https://openusd.org/release/spec_usdpreviewsurface.html
[usd-clips]: https://openusd.org/release/api/_usd__page__value_clips.html
[materialx-spec]: https://materialx.org/Specification.html
[usda-tests]: ../../crates/baozi-format-usd/src/usda/tests.rs
[usdc-tests]: ../../crates/baozi-format-usd/src/usdc/tests.rs
[usd-stage]: ../../crates/baozi-format-usd/src/stage.rs
[usdc-versions]: ../../crates/baozi-format-usd/src/usdc/versions.rs
[usd-compose]: ../../crates/baozi-format-usd/tests/composition.rs
[usd-implicit]: ../../crates/baozi-format-usd/tests/implicit_geometry.rs
[usd-prototype]: ../../crates/baozi-format-usd/src/stage/instancer/prototype.rs
[usd-mesh]: ../../crates/baozi-format-usd/src/mesh/tests.rs
[usd-material]: ../../crates/baozi-format-usd/src/material/tests.rs
[usd-tests]: ../../crates/baozi-format-usd/tests/usd.rs
[usdz-tests]: ../../crates/baozi-format-usd/tests/usdz.rs
[usd-instancing]: ../../crates/baozi-format-usd/tests/point_instancer.rs
[usd-visual]: ../../crates/baozi-format-usd/tests/visual_projection.rs
[usd-materialx]: ../../crates/baozi-format-usd/tests/materialx.rs
[usd-blend]: ../../crates/baozi-format-usd/tests/blendshapes.rs
[usd-export]: ../../crates/baozi-export-usd/tests/usd.rs
[usd-lights-export]: ../../crates/baozi-export-usd/src/visuals.rs
[ufbx]: https://github.com/ufbx/ufbx/blob/5955c5c0b042ac2dc6f32955ab206aaec0620cfc/README.md
[fbx-oracle]: ../testing/fbx-oracle.md
[fbx-conformance]: ../../tools/consumers/fbx-conformance/tests/conformance.rs
[fbx-binary]: ../../crates/baozi-format-fbx/tests/binary.rs
[fbx-ascii]: ../../crates/baozi-format-fbx/tests/ascii.rs
[fbx-geometry]: ../../crates/baozi-format-fbx/tests/geometry.rs
[fbx-scale-oracle]: ../../tools/consumers/fbx-conformance/tests/scale_inheritance.rs
[fbx-scale]: ../../crates/baozi-format-fbx/tests/scale_inheritance.rs
[fbx-curve-tests]: ../../crates/baozi-format-fbx/tests/curve_profiles.rs
[fbx-hierarchy]: ../../crates/baozi-format-fbx/tests/hierarchy.rs
[fbx-materials]: ../../crates/baozi-format-fbx/tests/materials.rs
[fbx-material-profiles]: ../../crates/baozi-format-fbx/tests/materials/profiles.rs
[fbx-material-oracle]: ../../tools/consumers/fbx-conformance/tests/materials.rs
[fbx-deform]: ../../crates/baozi-format-fbx/tests/deform.rs
[fbx-deform-animation]: ../../crates/baozi-format-fbx/tests/deform_animation.rs
[fbx-skin]: ../../crates/baozi-format-fbx/src/deform/skin.rs
[fbx-animation]: ../../crates/baozi-format-fbx/tests/animation.rs
[fbx-animation-layers]: ../../crates/baozi-format-fbx/tests/animation_layers.rs
[fbx-layer-impl]: ../../crates/baozi-format-fbx/src/animation/layers.rs
[fbx-curves]: ../../crates/baozi-format-fbx/src/animation/curve.rs
[fbx-binding]: ../../crates/baozi-format-fbx/src/animation/connections.rs
[collada-spec]: https://www.khronos.org/collada/
[collada-document]: ../../crates/baozi-format-collada/tests/document.rs
[collada-geometry]: ../../crates/baozi-format-collada/tests/geometry.rs
[collada-controllers]: ../../crates/baozi-format-collada/tests/controllers.rs
[collada-animation]: ../../crates/baozi-format-collada/tests/animation.rs
[collada-conformance]: ../../tools/consumers/collada-conformance/tests/conformance.rs
[3mf-core]: https://github.com/3MFConsortium/spec_core/blob/997b385e06f3/3MF%20Core%20Specification.md
[3mf-materials]: https://github.com/3MFConsortium/spec_materials/blob/d4d42dd75ca0/3MF%20Materials%20Extension.md
[3mf-production]: https://github.com/3MFConsortium/spec_production/blob/e7b7a5ab7051/3MF%20Production%20Extension.md
[3mf-import]: ../../crates/baozi-format-3mf/tests/threemf.rs
[3mf-export]: ../../crates/baozi-export-3mf/tests/threemf.rs
[draco-spec]: https://google.github.io/draco/spec/
[draco-decode]: ../../crates/baozi-draco/tests/decode.rs
[draco-limits]: ../../crates/baozi-draco/tests/resource_accounting.rs
[ktx2-spec]: https://registry.khronos.org/KTX/specs/2.0/ktxspec.v2.html
[ktx2-tests]: ../../crates/baozi-image-codec/src/ktx2/tests.rs
[ktx2-zstd-test]: ../../crates/baozi-image-codec/src/ktx2/tests.rs#L167
[texture-oracle]: ../testing/texture-oracle.md
[texture-targets]: ../../crates/baozi-image-codec/tests/texture_targets.rs
[jpeg-test]: ../../crates/baozi-image-codec/tests/texture_targets.rs#L82
[web-routing-test]: ../../crates/baozi-image-codec/tests/texture_targets.rs#L50
[transcode-tests]: ../../crates/baozi-postprocess/tests/transcode_images.rs
[cli-textures]: ../../crates/baozi-cli/tests/convert_textures.rs
[cli-ktx2-test]: ../../crates/baozi-cli/tests/convert_textures.rs#L303
[bvh-spec]: https://research.cs.wisc.edu/graphics/Courses/cs-838-1999/Jeff/BVH.html
[urdf-spec]: https://github.com/ros/urdfdom
[mjcf-spec]: https://mujoco.readthedocs.io/en/stable/XMLreference.html
[bvh-tests]: ../../crates/baozi-format-bvh/tests/import.rs
[urdf-tests]: ../../crates/baozi-format-robotics/tests/urdf.rs
[mjcf-tests]: ../../crates/baozi-format-robotics/tests/mjcf.rs
[robotics-roundtrip]: ../../crates/baozi/tests/motion_robotics_roundtrip.rs
[obj-spec]: https://www.loc.gov/preservation/digital/formats/fdd/fdd000507.shtml
[ply-spec]: https://www.loc.gov/preservation/digital/formats/fdd/fdd000501.shtml
[stl-spec]: https://www.loc.gov/preservation/digital/formats/fdd/fdd000504.shtml
[obj-tests]: ../../crates/baozi/tests/formats/obj.rs
[mtl-tests]: ../../crates/baozi/tests/formats/mtl.rs
[ply-tests]: ../../crates/baozi/tests/formats/ply.rs
[stl-tests]: ../../crates/baozi/tests/formats/stl.rs
[mesh-export]: ../../crates/baozi/tests/export_roundtrip.rs
