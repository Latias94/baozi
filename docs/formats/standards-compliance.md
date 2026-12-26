# Standards compliance and gaps

These tables describe the built-in runtime profiles of the Baozi `0.1.0` candidate.
Each row names the data the reader projects, the scene or evaluator behavior, and the output
available for that slice. Test links identify the exercised cases. Oracle links identify the
reference implementation, fixtures and observables. Implementation links can identify code
paths whose fixture coverage is unverified. The [maturity charter][maturity] governs release qualification.
[Format support](support-matrix.md) · [Tool comparison](comparison.md)

## Reading the tables

- **Supported** and **Partial** apply to the specific operations named in the row. A round trip
  through Baozi is regression evidence. Independent comparisons apply to their named fixtures.
- **Out of profile** identifies features outside the reader, evaluator or writer profile.
  **P2** marks deferred first-release scope. Draft and ratification labels refer to the upstream
  specification. **Unverified** identifies a gap in the evidence. **Inapplicable** identifies a
  stage with no corresponding operation, such as native export for an import-only format.
- Import defaults to Lenient. A recoverable deviation generally produces a warning in Lenient
  and an `InvalidData` error in Strict. Exceptions are noted in the relevant rows. Structural
  errors, input limits, cancellation and I/O authorization apply in both modes.
  [Import recovery policy][import-recovery] · [Parser boundaries][threat]
- Export has a separate mode. For `warn_loss` paths, Strict returns an unsupported-feature error
  with the named code and Lenient reports the code while applying the described loss.
  [Export loss policy][export-policy]
- The standalone language bindings use the readers and writers in these tables. Their smoke tests
  cover BVH, URDF, and MJCF imports, static frame baking, and GLB and USDZ readback.
  [WASM smoke tests](../../bindings/baozi-wasm/test/smoke.mjs) · [Python tests](../../bindings/baozi-python/tests/test_baozi3d.py)

## glTF 2.0 core

`format-gltf` reads the selected scene. `export-gltf` writes a scene. `eval` samples supported
tracks. The gltf-rs 1.4.1 differential tests check selected streams, scene selection and
accessor normalization. [Core specification][gltf-spec] · [Differential suite][gltf-differential]

In Baozi 0.2.0, Strict glTF import defaults to `GltfStrictPreset::KhronosValidator`.
It applies the direction and core rotation length tolerances, node rotation component bounds,
and skin weight sum policy of Khronos `glTF-Validator 2.0.0-dev.3.10`. Select the 0.1.x
checks with `GltfStrictPreset::Exact`, `GltfOptions::exact_strict()`, or
`--strict --gltf-strict-preset exact`. Use `GltfStrictTolerances` to override individual checks.
[Numeric tolerances](gltf.md#strict-numeric-tolerances) · [Validator release][gltf-validator] ·
[SimpleSkin regression][gltf-samples]

| Standard / Clause / Extension | Import | IR / Eval / Postprocess | Export | Strict / Lenient Behavior & Diagnostic Code | Evidence (Test / Oracle) | Gap / Priority |
| --- | --- | --- | --- | --- | --- | --- |
| JSON and GLB 2.0 | JSON or GLB | Shared document model | GLB, embedded `.gltf`, or `.gltf` plus `.bin` | Strict requires BIN to be second when present. Lenient warns `gltf-bin-padding` for excess BIN padding. | [BIN position and padding][gltf-compat], [GLB and JSON layouts][gltf-storage] | Supported containers |
| Scene selection, source IDs and extras | Default or explicit scene, including lazy reads of its buffers | Scene closure and source indices for retained entities | Emits scene and authored extras | With multiple scenes and no default, Strict fails and Lenient selects scene zero with `gltf-scene-selection`. | [Default selection test][gltf-selection-default], [selected resources oracle][gltf-selection], [source IDs][gltf-provenance], [extras writeback][gltf-extras] | Selected-scene profile |
| Buffers, views and dense accessors | BIN, data URI or relative file. Packed, interleaved, normalized and implicit-zero accessors | Typed attributes and index streams | Packed accessors and aligned views | Both modes check bounds. Lenient and an explicit Strict F32 extrema tolerance permit bounded rounding differences with `gltf-accessor-bounds`. [Bounds check][gltf-extrema] | [Normalization oracle][gltf-normalization], [buffer layouts and bounds][gltf-selection], [writeback][gltf-storage] | Supported subset |
| Sparse accessors | Overrides of explicit and implicit-zero bases | Resolved ordinary attributes and sparse morph deltas | Packs ordinary attributes and can write sparse morphs | Both modes check sparse index order and bounds. | [Sparse accessor oracle][gltf-selection], [sparse morph readback][gltf-deform-export] | Supported subset |
| Mesh primitive modes | All seven modes plus explicit or implicit indices | Typed topology | Writes glTF modes and triangulates scene polygons | Both modes check index bounds. Polygon triangulation can report `gltf.polygon_triangulation` on export. | [All-mode GLB fixture][gltf-core-mesh], [polygon export][gltf-polygons] | Supported topology projection |
| PBR metallic-roughness, textures and samplers | Factors, alpha, sidedness, PNG/JPEG sources and sampler state | Typed factors and texture bindings. Encoded images can be retained. | Factors, compatible bindings and embedded or external core images | Eligible Lenient fallback can use `gltf-texture-source`. Missing UVs for an exported material binding use `gltf.material_uv`. | [Material and sampler tests][gltf-material-import], [PNG and PBR readback][gltf-pbr-export], [JPEG framing][gltf-material-export] | Supported appearance data |
| Node hierarchy, TRS and matrices | Nodes with authored TRS or affine matrices | Local and world transforms | TRS and representable affine matrices | Both modes reject cycles and shared children. Lenient and an explicit Strict orthogonality tolerance can retain sheared matrices with `gltf-node-matrix-non-trs`. | [Graph and matrix tests][gltf-scene], [matrix writeback][gltf-export] | Supported subset |
| Skins | Joint palette, inverse binds and influence sets | CPU skinning and bounds. Front-face reflection uses per-vertex blended skin matrices (shared across glTF/FBX/USD/COLLADA) rather than `skin.skeleton`/LCA determinant alone. | Joint sets and inverse binds | Both modes reject out-of-closure joints. Lenient and the Khronos and fixed Strict sum policies warn on normalization with `gltf-skin-weight-rounding`. | [SimpleSkin oracle][gltf-samples], [closure][gltf-scene], [weights][gltf-mesh], [deformation][eval-deform], [two-set readback][gltf-deform-export] | Supported linear skinning |
| Morph targets | Position, normal and tangent deltas, and default or animated weights | Dense and sparse relative deltas | Dense and sparse deltas | Strict rejects optional custom morph attributes. Lenient skips them with `gltf-morph-custom`. | [Khronos morph fixtures][gltf-samples], [custom attributes][gltf-mesh], [deformation][eval-deform], [sparse writeback][gltf-deform-export] | Supported target semantics |
| Cameras | Perspective and orthographic projections | Projection, clip values and local axes | Supported projections | Export uses `gltf.optics_basis` for an unrepresentable basis. | [Camera selection and reflected axes][gltf-scene], [optics readback][gltf-optics-export] | Supported projection subset |
| Animation `LINEAR`, `STEP`, `CUBICSPLINE` | TRS and morph tracks, including cubic derivatives | Samples typed channels in seconds | Core modes and representable targets | Strict rejects quaternion samples outside tolerance. Lenient and an explicit Strict rotation tolerance can normalize keys with `gltf-animation-rotation`. | [Animation and rotation import][gltf-scene], [sampling][eval-animation], [core writer fixtures][gltf-export] | Supported interpolation and target subset |

## glTF extensions

The inventory uses Khronos `da88a3bbbe16`. Baozi supports 23 of the 28 ratified entries
in the profiles below. The inventory also covers nine in-progress
extension entries, three multi-vendor entries and three archived entries. The separately
published `KHR_meshopt_compression` release candidate and the community `KHR_audio_emitter`
draft also have rows. The registry's external-references project is a proposal. The
vendor-specific list has its own upstream inventory. [Pinned registry][gltf-registry] ·
[Pinned Khronos directory][gltf-extensions]

### Unrecognized extension policy

For an unrecognized `extensionsRequired` entry, both import modes return `InvalidData`
with `unsupported required glTF extension <name>`. Strict also rejects unknown optional
entries and payloads. Lenient warns `gltf-extension` once per name and can preserve raw JSON on
retained metadata hosts. A recognized extension on the wrong host fails in Strict and can warn
`gltf-extension-host` in Lenient. Strict also requires declarations for recognized occurrences.
During export, `gltf.extension_metadata` and `gltf.appearance_extension` apply when retained
unhandled metadata reaches the respective writer path. Custom handlers can define recognized
mappings. The P2 rows use this shared policy and its generic tests.
[Declaration policy][gltf-extension-check] · [Required-extension test][gltf-required-tests] · [Optional-extension tests][gltf-compat] ·
[Custom handlers][gltf-custom-import] · [Writer loss tests][gltf-losses]

| Standard / Clause / Extension | Import | IR / Eval / Postprocess | Export | Strict / Lenient Behavior & Diagnostic Code | Evidence (Test / Oracle) | Gap / Priority |
| --- | --- | --- | --- | --- | --- | --- |
| `KHR_animation_pointer` | Whole floating-point properties on materials, texture transforms, cameras and punctual lights. Node TRS, morph weights and boolean visibility. | TRS and weights use native channels. `evaluate_pointers_at` samples retained property pointers, including STEP visibility. | Writes native TRS and weight channels and supported property pointers. | Both modes reject duplicate targets, including aliases between core and pointer channels. An unsupported target fails in Strict or when the extension is required. Lenient may omit optional opaque targets with `gltf-animation-pointer`. Writer loss uses `gltf.animation_pointer`. | [Target tests][gltf-pointer-import], [sampling][eval-animation], [writer][gltf-pointer-export] | Whole-property profile |
| `KHR_draco_mesh_compression` | Configured decoder, including optional `baozi/draco` | Validates the decoder's accessor output | Decoded geometry can be exported with another encoding | Required Draco fails without a decoder. Optional Draco can use a readable accessor fallback. Lenient stale extrema use `gltf-draco-accessor-bounds`. | [Decoder dispatch and fallback][gltf-draco], [Draco GLB parity][draco-decode] | Supported decode subset. Draco encoding is unavailable. |
| `KHR_gaussian_splatting` | — | — | — | [Unrecognized extension policy](#unrecognized-extension-policy) | [Ratified registry entry][gltf-registry] | P2 |
| `KHR_interactivity` | — | — | — | [Unrecognized extension policy](#unrecognized-extension-policy) | [Ratified specification][gltf-interactivity] | P2 |
| `KHR_lights_punctual` | Directional, point and spot lights | Typed color, intensity, range and cones | Supported lights and placements | Strict checks declarations and hosts. Export can report `gltf.optics_basis`. | [Legal hosts][gltf-compat], [light values][gltf-scene], [light readback][gltf-optics-export] | Supported punctual data |
| `KHR_materials_anisotropy` | Strength, rotation and texture | Typed factors and one anisotropy binding | Factors, including animated rotation in supported paths | Strict checks extension hosts. Loss of a texture binding can use `gltf.material_uv`. | [Factor and texture import][gltf-material-import], [factor readback][gltf-pbr-export], [rotation writeback][gltf-export] | Supported slice |
| `KHR_materials_clearcoat` | Factor, roughness, weight/roughness textures and separate normal texture | Typed lobe and binding roles | Factor and roughness | Strict checks extension hosts. Export enforces binding representability. | [Factor and texture import][gltf-material-import], [factor readback][gltf-pbr-export] | Supported tested slice |
| `KHR_materials_diffuse_transmission` | Factor, RGB color, alpha-channel transmission texture and sRGB color texture | Typed factors, roles and pointer sampling | Factors with supported texture bindings. With volume, can omit dummy specular transmission. | Strict rejects out-of-range color. Lenient clamps with `gltf-diffuse-transmission-color-range`. | [Factor, bindings and range][gltf-material-import], [factor and texture writeback with volume][gltf-modern-materials], [pointer sampling][eval-animation] | Supported release-candidate slice. [Upstream specification][gltf-diffuse] |
| `KHR_materials_dispersion` | Nonnegative finite dispersion factor | Typed factor and pointer sampling | Dispersion factor | Negative and nonfinite values fail. | [Factor and range][gltf-material-import], [factor output][gltf-modern-materials], [pointer sampling][eval-animation] | Supported factor |
| `KHR_materials_emissive_strength` | Emissive multiplier | Typed factor | Multiplier on compatible materials | The scene checks for finite, nonnegative strength. The pointer writer reports `gltf.animation_pointer` if it would add the extension to an unlit material. | [Factor import][gltf-material-import], [factor readback][gltf-pbr-export], [unlit pointer writer][gltf-pointer-export] | Supported factor |
| `KHR_materials_ior` | Dielectric IOR | Typed factor | IOR factor | Strict checks extension declarations and hosts. | [Default IOR][gltf-material-import], [authored IOR readback][gltf-pbr-export] | Supported factor |
| `KHR_materials_iridescence` | Factor, IOR, thickness range and textures | Typed factors and roles | Factors | Strict checks extension hosts. Export enforces binding representability. | [Factor and texture import][gltf-material-import], [factor readback][gltf-pbr-export] | Supported tested slice |
| `KHR_materials_retroreflection` | — | — | — | [Unrecognized extension policy](#unrecognized-extension-policy) | [Ratified registry entry][gltf-registry] | P2 |
| `KHR_materials_sheen` | Color, roughness and textures | Typed factors and roles | Color and roughness factors | Strict rejects out-of-range sheen colors. Lenient can clamp with `gltf-sheen-color-range`. | [Factor, textures and range][gltf-material-import], [factor readback][gltf-pbr-export] | Supported tested slice |
| `KHR_materials_specular` | Strength, color and textures | Typed factors and roles | Factors | Strict checks extension hosts. Export enforces binding representability. | [Factor and texture import][gltf-material-import], [factor readback][gltf-pbr-export] | Supported tested slice |
| `KHR_materials_transmission` | Factor and texture | Typed factor and binding | Factor | Strict checks extension hosts. Export enforces binding representability. | [Factor and texture import][gltf-material-import], [factor readback][gltf-pbr-export] | Supported tested slice |
| `KHR_materials_unlit` | Unlit declaration | Typed unlit model | Unlit declaration | Strict checks extension declarations and hosts. | [Unlit import][gltf-material-import], [unlit emission][gltf-material-export] | Supported material model |
| `KHR_materials_variants` | Root catalog and primitive mappings with variant-only materials | Typed variant/material mappings and ID remapping | Writes surviving variants and mappings | Both modes reject invalid and duplicate source IDs. | [Variant tests][gltf-variants], [catalog and mappings readback][gltf-optics-export] | Supported mappings |
| `KHR_materials_volume` | Thickness, attenuation and texture | Typed factors and thickness binding | Factors and valid companion extension declarations | Without diffuse transmission, the writer can add a transmission declaration for volume. | [Thickness and bindings][gltf-material-import], [volume combinations][gltf-material-export], [diffuse transmission combination][gltf-modern-materials] | Supported tested slice |
| `KHR_mesh_quantization` | Normalized and unnormalized integer mesh attributes | Decoded typed attributes | Opt-in quantization of eligible attributes | Direction quantization loss uses `gltf.quantization`. | [Quantized attribute import][gltf-mesh], [encoding and readback][gltf-compression] | Supported attribute subset |
| `KHR_node_hoverability` | — | — | — | [Unrecognized extension policy](#unrecognized-extension-policy) | [Ratified registry entry][gltf-registry] | P2 |
| `KHR_node_selectability` | — | — | — | [Unrecognized extension policy](#unrecognized-extension-policy) | [Ratified registry entry][gltf-registry] | P2 |
| `KHR_node_visibility` | Node boolean `visible` defaults to `true`. Animation pointers require the enclosing extension object and use STEP `SCALAR` `UNSIGNED_BYTE` keys with either normalization setting. Zero means `false` and any other byte means `true`. | Visibility inherits through the node hierarchy for meshes and lights. Cameras, transforms and skin deformation remain active. | Writes hidden nodes and animated visibility as STEP with non-normalized `SCALAR` `UNSIGNED_BYTE` values. | Strict checks declarations, node hosts and payload fields and rejects `visible: null`. Lenient treats `null` as omitted. Both modes require a boolean when `visible` has a non-null value. | [Ratified specification][gltf-node-visibility], [import and animation tests][gltf-pointer-import], [Strict readback][gltf-export] | Supported |
| `KHR_texture_basisu` | Validates supported encoded KTX2 framing | Encoded bytes and bindings | Embedded or external Basis KTX2 | Invalid required payloads fail. Eligible Lenient fallback uses `gltf-texture-source`. | [KTX2 descriptor and level-length tests][gltf-material-import], [embedded readback][gltf-modern], [sidecar readback][gltf-export] | Supported container subset. [Codec details](#other-formats-and-texture-standards) |
| `KHR_texture_transform` | UV transform and UV set override on supported texture-info hosts | Typed binding transform, pointer sampling and eligible UV baking | Representable binding transforms | Strict validates the host. Pointer tracks affected by UV remapping follow `gltf.animation_pointer`. | [Host checks][gltf-compat], [UV baking][vrm-material-remap], [material readback][gltf-pbr-export], [pointer writer][gltf-pointer-export] | Supported binding subset |
| `KHR_xmp_json_ld` | Root packets and references on `asset`, `scene`, `node`, `mesh`, `material`, `image` and `animation` | JSON-LD packet metadata on the owning entities, with bounded fanout | Deduplicated packets and per-host references | Strict checks packet structure and host placement. Lenient can recover with `gltf-xmp` or `gltf-extension-host`. Export uses `gltf.xmp_packet`. | [All seven hosts and malformed input][gltf-xmp-import], [deduplication and losses][gltf-xmp-export] | Supported metadata projection |
| `EXT_mesh_gpu_instancing` | TRS attributes | Placement batches with bounds | Eligible TRS batches | Lenient rotation repair uses `gltf-instancing-rotation`. An explicit Strict tolerance enables bounded repair with `gltf-instance-rotation`. Valid custom instance attributes are omitted with `gltf-instancing-custom-attributes` in both modes. | [TRS, custom attributes and bounds][gltf-instancing], [readback][gltf-optics-export] | Supported TRS subset |
| `EXT_meshopt_compression` | `meshopt` feature decodes attributes, triangles and index sequences, including octahedral, quaternion and exponential filters | Decoded views share the import byte budget | Opt-in meshopt encoding | With the decoder disabled, required use returns `InvalidData` and optional use needs a readable fallback. | [Modes, filters, fallback and budget][gltf-meshopt], [strict compressed readback][gltf-compression] | Supported codec subset |
| `EXT_texture_webp` | Validates supported WebP framing | Encoded bytes and bindings | Embedded and sidecar WebP | Invalid required payloads fail. Eligible Lenient fallback uses `gltf-texture-source`. | [Fallback][gltf-material-import], [embedded readback][gltf-modern], [sidecar readback][gltf-export] | Supported container subset. [Codec details](#other-formats-and-texture-standards) |
| `EXT_lights_ies` | — | — | — | [Unrecognized extension policy](#unrecognized-extension-policy) | [Multi-vendor registry entry][gltf-registry] | P2 |
| `EXT_lights_image_based` | — | — | — | [Unrecognized extension policy](#unrecognized-extension-policy) | [Multi-vendor registry entry][gltf-registry] | P2 |
| `EXT_mesh_manifold` | — | — | — | [Unrecognized extension policy](#unrecognized-extension-policy) | [Multi-vendor registry entry][gltf-registry] | P2 |
| `KHR_materials_pbrSpecularGlossiness` | Legacy factors and textures, including authored core fallback | Typed specular-glossiness factors and bindings | Writes factors, both texture slots and their `KHR_texture_transform` payloads. Declares the extension required when a material lacks a core PBR fallback. | Import checks factor and texture validity. Export reports incompatible shading lobes or extension metadata with `gltf.material_extension` and incompatible texture roles with `gltf.texture_role`. | [Legacy import and core fallback][gltf-material-import], [Khronos Validator and Strict readback with and without fallback][gltf-spec-gloss-export], [archived registry entry][gltf-registry] | Supported legacy read and write slice |
| `KHR_techniques_webgl` | — | — | — | [Unrecognized extension policy](#unrecognized-extension-policy) | [Archived registry entry][gltf-registry] | P2 |
| `KHR_xmp` | — | — | — | [Unrecognized extension policy](#unrecognized-extension-policy) | [Archived registry entry][gltf-registry] | P2 |
| `KHR_accessor_float64` | — | — | — | [Unrecognized extension policy](#unrecognized-extension-policy) | [Review draft](https://github.com/KhronosGroup/glTF/pull/2397) | P2 |
| `KHR_audio_emitter` | — | — | — | [Unrecognized extension policy](#unrecognized-extension-policy) | [Community draft](https://omigroup.github.io/gltf-extensions/KHR_audio_emitter/) | P2 |
| `KHR_audio_graph` | — | — | — | [Unrecognized extension policy](#unrecognized-extension-policy) | [Proposal](https://github.com/KhronosGroup/glTF/pull/2421) | P2 |
| `KHR_collision_shapes` | — | — | — | [Unrecognized extension policy](#unrecognized-extension-policy) | [Review draft](https://github.com/KhronosGroup/glTF/pull/2370) | P2 |
| `KHR_materials_subsurface` | — | — | — | [Unrecognized extension policy](#unrecognized-extension-policy) | [Initial draft](https://github.com/KhronosGroup/glTF/pull/1928) | P2 |
| `KHR_meshopt_compression` | — | — | — | [Unrecognized extension policy](#unrecognized-extension-policy) | [Release candidate][gltf-khr-meshopt] | P2. The current codec uses `EXT_meshopt_compression`. |
| `KHR_physics_rigid_bodies` | — | — | — | [Unrecognized extension policy](#unrecognized-extension-policy) | [Review draft](https://github.com/KhronosGroup/glTF/pull/2424) | P2 |
| `KHR_texture_procedurals` | — | — | — | [Unrecognized extension policy](#unrecognized-extension-policy) | [Initial draft](https://github.com/KhronosGroup/glTF/pull/2381) | P2 |
| `EXT_texture_procedurals_mx_1_39` | — | — | — | [Unrecognized extension policy](#unrecognized-extension-policy) | [Review draft](https://github.com/KhronosGroup/glTF/pull/2381) | P2 |
| `KHR_texture_video` | — | — | — | [Unrecognized extension policy](#unrecognized-extension-policy) | [Initial draft](https://github.com/KhronosGroup/glTF/pull/2285) | P2 |

## VRM 0.x and 1.0

`format-vrm` projects both `extensions.VRM` and `VRMC_*` into `Scene::vrm`.
`baozi-eval/vrm` provides opt-in constraints and a stateful SpringBone solver. Applications
apply first-person visibility, expression blending, look-at and MToon rendering. The remapping
tests exercise appending a scene, extracting a subtree and compacting material IDs.
[VRM guide](gltf.md#vrm-0x-and-10) · [Facade feature definitions][facade] ·
[Scene editing][vrm-core] · [Material remapping][vrm-material-remap]

| Standard / Clause / Extension | Import | IR / Eval / Postprocess | Export | Strict / Lenient Behavior & Diagnostic Code | Evidence (Test / Oracle) | Gap / Priority |
| --- | --- | --- | --- | --- | --- | --- |
| VRM 0.x `meta` | Attribution, usage permissions and thumbnail texture-to-image resolution | Typed `VrmMeta` and remappable `ImageId` | See 0.x writeback below | A hybrid with `VRMC_vrm` fails in Strict. Lenient prefers 1.0 with `gltf-vrm-hybrid`. | [0.x specification][vrm0], [typed import and hybrid test][vrm0-import] | Supported import slice |
| VRM 0.x `humanoid` | Bone array, `-1` sentinel and thumb-bone name mapping | Typed humanoid bone IDs | See 0.x writeback below | Invalid non-sentinel IDs use the `gltf-vrm0` recovery path where applied. | [Bone and sentinel assertions][vrm0-import], [projection diagnostics][vrm0-recovery] | Supported authored bone mapping |
| VRM 0.x `firstPerson` / look-at | Mesh annotations, head offset, mode and degree ranges | Typed annotations fan out from logical meshes to scene nodes | See 0.x writeback below | Recoverable mesh and flag errors use `gltf-vrm0`. Runtime look-at and visibility evaluation are inapplicable to the data projection. | [First-person and look-at assertions][vrm0-import], [projection diagnostics][vrm0-recovery] | Supported authored settings |
| VRM 0.x `blendShapeMaster` | Selected preset name mappings, percent weights, morph, material and `_MainTex_ST` binds | Typed binds with node and material remapping | See 0.x writeback below | Recoverable invalid binds use `gltf-vrm0`. | [Expression assertions][vrm0-import], [projection diagnostics][vrm0-recovery], [material remapping][vrm-material-remap] | Supported authored binds |
| VRM 0.x `secondaryAnimation` | Bone groups, sphere colliders, branching chains and `stiffiness` | Typed SpringBone with evaluator support | See 0.x writeback below | Lenient accepts the `stiffness` alias. Recoverable invalid parameters use `gltf-vrm0`. | [Chain and alias assertions][vrm0-import], [projection diagnostics][vrm0-recovery], [V0 and V1 gravity and length test][vrm-spring-eval] | Supported projection and solver slice |
| VRM 0.x `materialProperties` | `VRM/MToon`, supported `VRM/Unlit*`, and `VRM_USE_GLTFSHADER` | Toon factors, roles and normalized MToon material metadata | The material writer can emit compatible `VRMC_materials_mtoon` from typed material data | Recoverable material or texture problems use `gltf-vrm0-material`. | [MToon and unlit mapping][vrm0-import], [material recovery][vrm0-material-recovery], [typed MToon writer][gltf-material-export] | Supported data projection. Legacy avatar export follows the next row. |
| Native VRM 0.x avatar writeback | — | Typed `VrmSpecVersion::V0` | Lenient detaches avatar, spring and constraint data into `extras.baoziVrmMetadata` | Strict rejects and Lenient warns `gltf.vrm_version`. | [V0 writeback loss test][vrm0-export-loss] | Out of profile for native 0.x output |
| `VRMC_vrm` metadata and humanoid | Full VRM 1.0 profile (`meta` required fields/canonical license URL/license enums and all 15 `REQUIRED_V1_BONES`), plus optional bones and thumbnail | Typed bone and image IDs with shared `VrmAvatar::v1_profile_issues()` validation. `Scene::validate()` preserves partial IR for Lenient repair; scene selection and subtree extraction drop the avatar if they remove an authored required bone. | Writes `VRMC_vrm` only when `is_complete_v1_profile()` holds; incomplete profiles fail Strict or detach to `extras.baoziVrmMetadata` in Lenient with `gltf.vrm_avatar`. | Strict rejects missing `meta`/`humanoid`, incomplete `meta` attribution/license fields or invalid enums, and missing required bones. Lenient preserves authored values with `vrm.avatar_profile`, `vrm.avatar_meta`, or `vrm.avatar_humanoid`. Required references outside the selected scene fail; optional filtered references report `gltf.vrm_avatar_reference`. | [VRM 1.0 specification][vrm1], [metadata and selection][vrm-import], [bone removal][vrm-core], [avatar readback][vrm-export] | Supported full VRM 1.0 profile |
| `VRMC_vrm` first-person, look-at and expressions | Mesh annotations, look-at settings, morph and material binds | Typed bindings remap with the scene | Writes representable entries with exported IDs | Out-of-scene optional references can report `gltf.vrm_avatar_reference`. A renderer is responsible for evaluating these settings. | [Avatar import][vrm-import], [ID remapping][vrm-core], [generated mesh nodes and avatar readback][gltf-export] | Supported authored data |
| `VRMC_materials_mtoon` | MToon factors and supported texture slots | Typed toon parameters and binding roles | Emits supported material slots and selected metadata | Export emits `gltf.appearance_extension` for unhandled material extension metadata that reaches the loss path. | [MToon specification][vrm-mtoon], [typed import][vrm-import], [material output and losses][gltf-material-export] | Supported material data |
| `VRMC_springBone` | Joints, groups and sphere/capsule colliders | `VrmSpringBoneSolver` steps typed chains with gravity, stiffness, center frame and collisions. Skin palettes refresh after a step. | Writes supported spring data | Required out-of-scene references fail import. Optional incomplete chains can be dropped with `gltf.vrm_spring`. | [SpringBone specification][vrm-spring], [chain import][vrm-import], [remapping][vrm-core], [solver tests][vrm-spring-eval], [spring readback][vrm-export] | Supported authored and runtime slice |
| `VRMC_node_constraint` | Roll, aim and rotation constraints | `VrmConstraints` evaluates in the authored basis. Scene edits remap IDs. | Writes supported bindings | Cycles fail. Optional filtered bindings can report `gltf.vrm_constraint` on import, and missing output nodes use the same code on export. | [Constraint specification][vrm-constraint], [reference and cycle tests][vrm-import], [constraint evaluator][vrm-eval], [constraint readback][vrm-export] | Supported constraint types |

## OpenUSD runtime profile

The reader resolves a bounded LIVRPS subset and projects the composed scene. The writer emits a
single scene layer with optional texture sidecars or packaging. Composition arcs and original
shader graphs are outside the authoring profile. The OpenUSD oracle checks particular skeletal,
morph and mesh fixtures. [USD guide](usd.md) · [Runtime profile decision][usd-adr] ·
[Oracle scope and pins][usd-oracle] · [Executable oracle][usd-oracle-tests]

| Standard / Clause / Extension | Import | IR / Eval / Postprocess | Export | Strict / Lenient Behavior & Diagnostic Code | Evidence (Test / Oracle) | Gap / Priority |
| --- | --- | --- | --- | --- | --- | --- |
| USDA 1.0 | UTF-8 text layer and supported typed values | Layer data projects to a scene | USDA 1.0 | Both modes enforce syntax and bounds on structure, values and bytes. | [Text grammar and bounds][usda-tests], [cross-encoding import][usd-tests], [writer readback][usd-export] | Supported layer subset |
| USDC Crate 0.8.0 | Bootstrap, tables and supported typed values | Bounded layer decoding and scene projection | Writes Crate 0.8.0 | Malformed tables and out-of-bounds offsets fail in both modes. | [Crate decoding and bounds][usdc-tests], [writeback][usd-export], [skeletal oracle][usd-oracle-tests] | Supported layer subset |
| USDC Crate 0.9.0 | Scalar and array `SdfTimeCode` | Decodes values to doubles and packed double arrays | Uses writer version 0.8 | Invalid value representations fail. Use of the new representation before 0.9 fails. | [`SdfTimeCode` and version cases][usdc-versions], [upstream Crate history][usd-crate] | Supported container slice |
| USDC Crate 0.10.0 | Scalar and array `SdfPathExpression` | Decodes bounded strings | Uses writer version 0.8 | Invalid value representations fail. Expression evaluation is inapplicable to the string decoder and outside the runtime profile. | [`SdfPathExpression` and version cases][usdc-versions] | Supported container slice |
| USDC Crate 0.11.0 | Decodes `SdfRelocates` path pairs, including layer metadata | Authored mappings reach composition validation | Uses writer version 0.8 | Malformed pairs fail. Authored relocation reports `usd.composition` under the recovery policy. | [`SdfRelocates` and invalid-index cases][usdc-versions], [relocation policy cases][usd-compose-losses] | Supported container slice |
| USDC Crate 0.12–0.14, including `TsSpline` and `VtArrayEdit` | Rejected at the version gate | — | — | Both modes return `InvalidData` with `unsupported USDC version`. The regression fixture explicitly tests 0.12.0. | [Version gate][usdc-version-gate], [version test][usdc-versions], [upstream version history][usd-crate] | Out of profile |
| USDZ | Stored, 64-byte-aligned ZIP with USDA or USDC first | Confined package namespace | Aligned package with Crate 0.8 root and supported textures | Both modes reject compressed, misaligned or escaping members. | [Container and path cases][usdz-tests], [writeback][usd-export], [USDZ specification][usdz-spec] | Supported package subset |
| LIVRPS `subLayers` | Ordered layer stacks | Stronger local opinions win | — | Conflicting explicit time-code rates use `usd.composition`. Cycles and expansion limits fail in both modes. | [Sublayer/override test][usd-compose-sublayers], [limits and cycles][usd-compose], [rate check][usd-compose-layers] | Bounded static composition |
| LIVRPS `inherits` | Composes class and prim opinions | Inherited opinions can win over variants, references, payloads and specializes | — | Unresolved local targets go through `usd.composition`. | [Precedence fixture][usd-compose-precedence], [target handling][usd-compose-stack] | Bounded static composition |
| LIVRPS `variantSets` | Single, multiple and nested sets with stronger selections | Selected opinions project into the composed namespace | — | Both modes validate authored branch structure and bound expansion. | [Nested variant composition][usd-compose-sublayers], [text branch cases][usda-tests], [Crate branch cases][usdc-tests] | Static selections |
| LIVRPS `references` | Internal and external arcs, with supported list ops | Descendant overrides and declaring-layer asset anchoring | — | Missing targets and recoverable sidecar failures use `usd.reference`. Cycles and limits fail in both modes. | [Arc list edits and precedence][usd-compose], [declaring-layer namespace and missing references][usd-tests] | Bounded static composition |
| LIVRPS `payload` | Eagerly composes supported payload arcs and list edits | Projects loaded opinions | — | Non-identity time mapping uses `usd.composition`. | [Payload and precedence cases][usd-compose], [arc validation][usd-compose-stack] | Eager loading |
| LIVRPS `specializes` | Composes class and prim opinions | Fills weaker opinions in the composed prim | — | Unresolved local targets go through `usd.composition`. | [Precedence fixture][usd-compose-precedence], [target handling][usd-compose-stack] | Bounded static composition |
| `over` opinions | Merges authored overrides with referenced or layered definitions | A standalone `over` can host descendant opinions without creating its own scene node | — | A pure `over` with no definition stays unprojected. A dedicated warning is inapplicable to inactive opinions. | [Sublayer overrides][usd-compose-sublayers], [pure-over prototype case][usd-instancing] | Bounded static composition |
| `relocates` | Reads authored mapping | — | — | Strict rejects and Lenient reports `usd.composition` and leaves the namespace unrelocated. | [Relocation mode case][usd-compose-losses], [Crate decoding][usdc-versions] | Out of profile for composition |
| Value clips | Recognizes clip metadata | — | — | Strict rejects and Lenient reports `usd.composition` and skips clip metadata. | [Clip mode case][usd-compose-losses], [upstream value clips][usd-clips] | Out of profile |
| Non-identity `LayerOffset` | Detects mapping on sublayers, references and payloads | — | — | Strict rejects and Lenient skips the arc with `usd.composition`. Sublayer and reference cases are tested. | [Offset mode cases][usd-compose-losses], [shared reference/payload path][usd-compose-stack] | Out of profile |
| `UsdGeomXformable` and imageable visibility | Only transform ops after the last `!resetXformStack!` are evaluated. Static visibility follows the prim namespace. | Meshes, lights and cameras stay attached. Inherited invisibility is copied to a detached transform root so changing that root's visibility can reveal its attachments. | Writes static node visibility in all three encodings. | Animated matrices and inverse scale use `usd.xform_animation`. Animated visibility uses `usd.visibility_animation`, with the default visibility used in Lenient. Hidden attachments are validated like visible ones. | [Ops and animation][usd-xforms], [visibility mode cases][usd-visual], [Strict writeback and restoration][usd-export] | Supported projection subset |
| Prim `displayName` | Uses authored labels instead of prim identifiers for the stage default prim, projected nodes, meshes, cameras, lights and skins. | Labels are independent of prim paths used to resolve bindings. | Authors labels separately from generated prim identifiers. | — | [Repeated roundtrip][usd-export] | Supported on projected prims and attachments |
| `UsdGeomMesh` | Polygons, winding, primvars and holes | Attribute domains and typed topology | Polygon meshes and selected primvars | Strict rejects unsupported subdivision. Lenient projects the control cage with `usd.subdivision`. Nondefault mesh time samples can use `usd.mesh_time_samples`. | [Cage, holes and primvar tests][usd-mesh], [mesh writeback][usd-export] | Supported polygon subset |
| `primvars:displayColor` and `primvars:displayOpacity` | Meshes and implicit shapes inherit each constant attribute independently, with its indices and color space. A local value overrides inheritance. An authored `None` or a nonconstant ancestor opinion stops inheritance for that attribute. | Combines RGB and alpha in the projected color channel, preserving a local mesh interpolation domain. | Writes projected display attributes on USD geometry or as GLB `COLOR_0`. | Malformed consumed constants use `usd.primvar`. | [Inheritance, overrides and blocks][usd-implicit], [GLB color projection][usd-display-glb] | Constant inheritance subset |
| `GeomSubset` | Material subsets and face data | Splits material primitives and remaps attributes | Writes material subsets | Unsupported subset membership and overlaps use `usd.geom_subset`. | [Subset cases][usd-mesh], [subset readback][usd-export] | Supported material subsets |
| `PointInstancer` | Static transforms, shared prototypes and `invisibleIds` | Placement batches with mask and affine transforms | GLB can write eligible TRS batches. Lenient USD export expands batches. | Unsupported instancer features, such as nonempty `inactiveIds`, use `usd.point_instancer`. The USD writer rejects batches in Strict. Lenient expands them into separate mesh prims with `usd.instancing`. | [Instancer tests][usd-instancing], [OpenUSD fixture scope][usd-oracle], [GLB instancing tests][usd-instancing-glb], [USD writer loss path][usd-instancing-loss] | Static subset. Native instancer authoring is out of profile. |
| Implicit `Cube`, `Sphere`, `Cylinder`, `Cylinder_1`, `Cone`, `Capsule`, `Capsule_1` | Static axis and size opinions with schema defaults | Bounded triangles, normals, UVs and display attributes. Supports static instancer prototypes. | Tessellated data can enter the ordinary mesh pipeline | Animated dimensions fail Strict and use the default or earliest sample in Lenient with `usd.mesh_time_samples`. | [Seven shapes, animation and limits][usd-implicit], [upstream schema][usd-geom-spec] | Static dimension projection |
| `UsdShade` / `UsdPreviewSurface` | Supported bindings, metallic and specular workflows, UV readers, transforms and texture channels | Typed shading factors and texture bindings | Supported Preview Surface graphs | Unsupported connections use `usd.material_connection` where consumed. | [Shader and binding cases][usd-material], [material writeback][usd-export-materials], [Preview Surface specification][usd-preview] | Supported network subset |
| MaterialX | Selected Standard Surface and Preview Surface graphs | Projects supported shader, texture and UV operations | See Preview Surface for the target profile | Unsupported consumed nodes and normal-map spaces use `usd.materialx_node` and `usd.materialx_normal`, respectively. | [Graph and mode cases][usd-materialx], [MaterialX specification][materialx-spec] | Supported projection subset |
| `UsdSkel` | Inherited bindings, joint lists, bind and rest transforms, linear skinning and sampled joint TRS from `skel:animationSource`. | Projects joint hierarchy and motion even without mesh bindings or bind transforms. Mesh bindings reuse one joint hierarchy and motion per skeleton. CPU deformation and bounds are available for skinned meshes. | Linear skinning and a supported timeline | For dual-quaternion skinning, Strict rejects with the unsupported-skin-method error and Lenient keeps rigid geometry with `usd.skel_method`. | [Meshless motion, shared rigs and skinning cases][usd-skel], [OpenUSD skin oracle][usd-oracle-tests], [deformation readback][usd-export] | Supported linear subset. Dual-quaternion skinning is out of profile. |
| `UsdSkel` `BlendShape` | Dense and sparse position/normal offsets and mapped weights | Morphs can evaluate before skinning | Supported morphs and a representable timeline | In-betweens fail Strict and keep the primary shape and weights in Lenient with `usd.skel_blend_shape_inbetweens`. | [BlendShape cases][usd-blend], [OpenUSD morph/skin oracle][usd-oracle-tests], [writeback][usd-export] | Supported primary shapes. In-betweens are out of profile. |
| `UsdGeomCamera` | Perspective and orthographic projections | Typed optics | Supported projections | Authored clipping-plane approximations use `usd.camera_projection` on import. The writer reports that code for implicit perspective aspect ratio or far clipping distance. | [Projection tests][usd-visual], [camera writeback and range][usd-export] | Supported projection subset |
| `UsdLux` | Hard distant, point and rectangular emitters | Typed directional, point and area lights | Writes directional, point and rectangular emitters. | Nonzero distant angles and finite sphere/disk lights fail Strict and are approximated in Lenient with `usd.light_shape`. | [Emitter values][usd-tests], [schema-default and mode cases][usd-visual], [writer branches][usd-lights-export], [hidden directional light readback][usd-export] | Supported projection subset |
| Other imageable prim types, for example `BasisCurves` | May keep hierarchy without renderable geometry | No matching scene geometry in this profile | — | Strict rejects unsupported prim types at projection. Lenient reports `usd.prim_type`. | [Unsupported-imageable case][usd-visual], [unfiltered Pixar fixture][usd-oracle-tests] | Out of profile |

## FBX 7.1–7.7

The pinned ufbx oracle compares world-space polygon corners for selected static meshes, pivots
and animated skinning. Separate oracle cases compare uniform animated `Rrs` and selected DCC
material mappings. Baozi's FBX profile is import-only. Cross-format readback refers to a separate
writer's representable scene data. [FBX guide](fbx.md) · [Oracle fixtures and observables][fbx-oracle]

| Standard / Clause / Extension | Import | IR / Eval / Postprocess | Export | Strict / Lenient Behavior & Diagnostic Code | Evidence (Test / Oracle) | Gap / Priority |
| --- | --- | --- | --- | --- | --- | --- |
| Binary FBX 7.1–7.7 | Versioned 32/64-bit records and zlib property arrays | Bounded typed tree and scene projection | — | Invalid versions, records and compressed ranges fail in both modes. | [Version, byte order and inflate tests][fbx-binary] | Supported container subset |
| ASCII FBX 7.1–7.7 | Versioned syntax and typed property arrays | Same scene projection | — | Invalid version or record structure fails. | [ASCII version and syntax tests][fbx-ascii] | Supported container subset |
| FBX 6.x and legacy `Takes` / `KFCurve` animation | Version rejected on direct import | — | — | `InvalidData` at the version gate in both modes. Legacy curve decoding is inapplicable after that rejection. This applies to 6.x legacy animation. | [Binary version cases][fbx-binary], [ASCII version cases][fbx-ascii], [version gate][fbx-version] | P2, out of profile |
| Geometry and `LayerElement*` | F64 polygon control points and material splits, with supported normal, tangent, binormal, UV, color and smoothing mappings | Vertex and corner attributes | Selected geometry converts to GLB | Bad indices fail in both modes. Recoverable unsupported mappings use `fbx.geometry.layer`. | [Geometry and loss cases][fbx-geometry], [world-space oracle and GLB readback][fbx-conformance] | Supported mesh subset |
| NURBS and other non-mesh geometry attachments | Unsupported attached `Geometry` types skip scene projection | — | — | Strict rejects an unsupported attached geometry, Lenient skips it with `fbx.unsupported_geometry`. Dedicated NURBS fixture coverage is unverified. | [Attachment dispatch][fbx-geometry-dispatch] | Out of profile |
| Transform pivots and `InheritType` | Local and geometric pivots, static `RrSs` / `RSrs` / `Rrs`, translation under a static compensated parent, and uniform-scale `Rrs` / `segmentScaleCompensate` | TRS anchors and bounded reciprocal scale tracks | Animated pivot fixture converts to Strict-readable GLB | Animated anisotropic compensation or noninvertible scale tracks use `fbx.animated_inheritance`. | [Pivots and static inheritance][fbx-hierarchy], [animated scale and losses][fbx-scale], [uniform-scale oracle][fbx-scale-oracle], [pivot readback][fbx-conformance] | Bounded transform profile |
| Lambert and Phong | Common factors and texture bindings | Typed legacy shading and material slots | — | An unrecognized shading model in the legacy path uses `fbx.material_shader`. | [Legacy factors and textures][fbx-materials], [shader recovery path][fbx-legacy-shading] | Supported appearance subset |
| Blender Principled | Recognized Phong/PBR properties and texture roles | Projects supported factors to metallic-roughness | — | Unrecognized consumed maps use `fbx.texture_slot`. | [Blender material and texture cases][fbx-materials] | Supported mapping subset |
| 3ds Max Physical, PBR, glTF and OpenPBR | Recognized class IDs, factors, compatible map slots and switches | Typed material factors and workflow | — | Unsupported enabled shader lobes can use `fbx.material_lobe`. | [Distinct profile tests][fbx-material-profiles], [selected Max fixture oracle][fbx-material-oracle] | Supported mapping subset |
| Arnold Standard Surface | Recognized implementations and binding table semantics | Projects supported lobes, parameters and map slots | — | Non-grayscale opacity uses `fbx.material_opacity`. Unsupported authored lobes use `fbx.material_lobe`. | [Arnold projection and loss tests][fbx-material-profiles], [selected Arnold fixture oracle][fbx-material-oracle] | Supported mapping subset |
| Maya StingrayPBS | Recognized bindings, PBR factors and map switches | Enabled bound maps can replace their factors | — | Tested map precedence follows the active switch and availability. | [Map activation test][fbx-material-profiles], [selected Stingray fixture oracle][fbx-material-oracle] | Supported direct material mappings |
| Skin `Normalize` and `TotalOne` | Cluster weights and link transforms | Linear influences, plus a per-mesh remainder joint for `TotalOne` where needed | — | Out-of-range TotalOne sums can use `fbx.skin_total_one`. | [Weight and deformation cases][fbx-deform], [selected animated skin oracle][fbx-conformance] | Supported linear subset |
| Skin `Additive` | Pure Additive clusters without `AssociateModel` and with bounded weight sums | Linear influences and a per-mesh remainder | — | Unsupported associations, mixed modes or excess weight sums use `fbx.skin_additive` in the tested cases. | [Remainder and loss tests][fbx-deform] | Partial linear projection |
| `DualQuaternion` and other non-linear skinning | Skips unsupported skin method in Lenient | Keeps geometry without that skin | — | Strict rejects and Lenient warns `fbx.skinning_type`. Dedicated FBX dual-quaternion fixture coverage is unverified. | [Skin method dispatch][fbx-skin] | Out of profile |
| Blend shapes and in-betweens | Sparse shape offsets and supported monotonic thresholds | Canonical morph targets, piecewise basis weights and threshold animation keys | — | Unsupported thresholds use `fbx.blend_inbetween`. Lenient retains the primary shape when available. | [Shape and threshold tests][fbx-deform], [animated thresholds][fbx-deform-animation] | Supported subset |
| Animation stacks and track projection | Stack bounds, named clips, supported step, linear and cubic segments | Sampled scene channels in seconds and animated pivot nodes | Selected pivot animation converts to GLB | Loss of an unrepresentable mixed channel can use `fbx.animation_channel`. | [Stack, clip and mixed-track cases][fbx-animation], [pivot oracle and readback][fbx-conformance] | Supported projection subset |
| Animation layer `Mute` / `Solo` and accumulation | Selects contributing layers, reads layer weights and supported blend and accumulation modes | Quaternion, by-channel and scale compositions are projected to sampled tracks | — | The animation output path can diagnose unrepresentable channels with `fbx.animation_channel`. | [Mute, solo, accumulation and animated weights][fbx-animation-layers], [mixed-track mode case][fbx-animation] | Bounded layer projection |
| Weighted cubic and pre/post extrapolation | Weighted cubic timing and Linear, Cycle and Mirror extrapolation within clip bounds | Sampled curves with bounded work | — | Invalid source tangents fail. Expanded tracks consume the decode budget. | [Weighted timing, extrapolation and budget cases][fbx-curve-tests], [tangent validation][fbx-curves] | Clip-bounded projection |

## Other formats and texture standards

### COLLADA and 3MF

[COLLADA guide](collada.md) · [3MF guide](threemf.md)

| Standard / Clause / Extension | Import | IR / Eval / Postprocess | Export | Strict / Lenient Behavior & Diagnostic Code | Evidence (Test / Oracle) | Gap / Priority |
| --- | --- | --- | --- | --- | --- | --- |
| COLLADA 1.4.0 / 1.4.1 / 1.5.0 document and placement | `.dae`, scene discovery, local node instances and ordered transforms | Scene units, up axis and authored transform stacks | — | DTDs, duplicate IDs and node cycles fail in both modes. Accepted ID whitespace in Lenient follows `collada.xml_id`. | [Khronos specifications][collada-spec], [document and graph cases][collada-document], [1.5 SIDREF cases][collada-controllers] | Supported document subset. Native export is inapplicable. |
| COLLADA geometry | Indexed polygons, lines, triangle strips and fans with corner streams | F64 positions and typed corner attributes | — | Polygon holes fail Strict. Lenient can skip those polygons with `collada.polygon_holes`. | [Geometry and hole tests][collada-geometry], [selected mesh conversion cases][collada-conformance] | Supported geometry subset. Polygon holes are out of profile. |
| COLLADA `profile_COMMON`, cameras and lights | Lambert, Phong, Blinn and Constant with supported textures/opacity. Perspective/orthographic cameras and common lights. | Typed shading and optics data | — | A consumed effect without `profile_COMMON` fails Strict. Lenient can substitute a default material with `collada.effect`. | [Shading, resource and optics tests][collada-appearance], [effect selection][collada-effect], [consumer tests][collada-conformance] | Supported common effects and optics. Programmable effect evaluation is out of profile. |
| COLLADA controllers | Skin and bind-shape matrices, scoped joints, weights, normalized and relative position morphs | Supports morphs under skin and CPU deformation | — | Structural controller failures including cycles, joint ranges and mismatched target counts fail in both modes. | [Controller cases][collada-controllers], [Assimp animated-skin fixture][collada-conformance] | Supported linear skin and position morph subset |
| COLLADA animation | Scoped SIDs, clips, STEP and LINEAR, plus Bézier with segment-third time handles | TRS, component and morph channels | — | Unsupported timing can use `collada.animation_curve`. Unsupported channel projection can use `collada.animation_projection`. | [Animation and timing tests][collada-animation], [projection loss path][collada-projection], [selected animated fixture][collada-conformance] | Bounded track projection |
| 3MF Core | Stored/Deflate OPC package, indexed triangle objects, build and component transforms, and source units | Shared F64 geometry, placements and base materials | Self-contained package | Lenient can recover the conventional start part with `3mf.missing_start_part`. Other Lenient recovery codes include `3mf.missing_content_types`, `3mf.content_type_mismatch` and `3mf.missing_relationship`. | [Core 1.4.0][3mf-core], [package and geometry tests][3mf-import], [native writeback][3mf-export] | Supported scene interchange subset |
| 3MF Materials | Base materials, color groups and textured corner UVs with PNG/JPEG | Corner color/UV domains and shared images | Writes representable native appearance | For a referenced unsupported optional group, Strict rejects and Lenient falls back to plain appearance with `3mf.unsupported_property`. Required unsupported Materials resources fail in both modes. Writer layering loss uses `3mf.property_layers`. | [Materials 1.2.1][3mf-materials], [corner projection tests][3mf-import], [appearance and loss tests][3mf-export], [import group handling][3mf-property-loss], [required resource handling][3mf-required] | Supported simple appearance. Composite and layered property evaluation are out of profile. |
| 3MF Production | Traverses model parts reached from build or component placements | Part-scoped object IDs and shared instances | Writes one model part with shared geometry | Both modes enforce package confinement, cycles and expanded node limits. The projection reads placement paths and IDs. A dedicated UUID/part-topology warning is inapplicable to this scene profile. | [Production 1.2.0][3mf-production], [part and limit tests][3mf-import], [placements source][3mf-placements], [writer readback][3mf-export] | Supported assembly projection. Production UUIDs and native multi-part authoring are out of profile. |
| 3MF printability and extensions outside the profile | Accepts surface geometry, including open meshes | Scene representation | Can write supported open meshes | Watertightness checking is inapplicable to surface interchange. Unknown required extension prefixes return `InvalidData` in both modes. | [Open surface import][3mf-import], [open surface output][3mf-export], [required extension gate][3mf-required] | Out of profile for manufacturing validation |

### Draco, KTX2 and raster texture delivery

Draco refers to the bitstream version. KTX2 refers to texture payloads carried by glTF plus
codec output. The independent texture oracle covers plain UASTC. The Zstd tests inspect framing,
inflate each level and check Baozi readback. [Texture codec API][image-codec] ·
[Texture interoperability oracle][texture-oracle] · [CLI texture options][support-matrix]

| Standard / Clause / Extension | Import | IR / Eval / Postprocess | Export | Strict / Lenient Behavior & Diagnostic Code | Evidence (Test / Oracle) | Gap / Priority |
| --- | --- | --- | --- | --- | --- | --- |
| Draco 2.2 mesh bitstream | Optional `DracoMeshDecoder` through glTF or direct decoder calls | Supported triangle, attribute and strip cases, with budgeted work and output | Decoded geometry can be written in another encoding | Both modes enforce header, output layout and byte/work bounds. glTF fallback follows the extension row. | [Draco specification][draco-spec], [Google-derived triangle and strip comparisons][draco-decode], [resource accounting][draco-limits] | Supported mesh decode subset |
| Draco older streams, point clouds and out-of-profile strips | Built-in mesh decoder rejects these inputs | — | Draco encoding is unavailable | Unsupported headers and strip topology fail built-in decode with `InvalidData`. Import fallback applies when eligible and the decoder is absent. A write diagnostic for a native Draco encoding is inapplicable. | [Header rejection cases][draco-decode], [strip bounds][draco-strips], [decoder header and error mapping][draco-header] | Out of profile |
| KTX2 UASTC LDR 4×4, scheme `0` | Validates supported framing and retains encoded bytes through `KHR_texture_basisu` | `TextureTranscoder::ktx2_uastc()` makes blocks with optional mipmaps | GLB/glTF can carry the encoded KTX2 | Codec size and byte limits apply independently of import mode. | [KTX2 specification][ktx2-spec], [DFD and level tests][ktx2-tests], [GLB readback][gltf-modern], [independent plain-UASTC oracle][texture-oracle] | Supported container and encoder slice |
| KTX2 UASTC LDR 4×4 + Zstd, scheme `2` | Validates the supported DFD and level layout | `TextureTranscoder::ktx2_uastc_zstd()` uses `ruzstd` `Fastest` per level | GLB/glTF can carry the encoded KTX2 | Both import modes check required-source framing. The codec enforces output limits and polls cancellation at available boundaries. | [Per-level layout and inflation][ktx2-zstd-test], [KTX2 import framing][gltf-material-import], [CLI readback and presets][cli-ktx2-test] | Supported framing and write/readback slice. Independent Zstd/Basis interoperability is unverified here. |
| KTX2 ETC1S / BasisLZ | Validates supported descriptor and level framing | Encoded payload passthrough | GlTF writer admits compatible KTX2 framing | Required malformed data fails. Pixel decode through `decode_image_rgba8` reports `unsupported encoded image format` for unsupported encodings. An ETC1S encode diagnostic is inapplicable to the available codec targets. | [Basis extension specification][gltf-basisu], [ETC1S import framing][gltf-material-import], [writer validation tests][gltf-material-export], [pixel decode boundary][image-decode], [codec target list][image-codec] | Container projection only. ETC1S encoding and Basis pixel decoding are out of profile. |
| PNG / JPEG and WebP routing | Format-specific encoded image admission | PNG, lossy RGB JPEG for opaque color, or lossless WebP. `web()` uses JPEG for opaque color and WebP for other uses. | Writers can carry the compatible media types | Explicit JPEG rejects nonopaque or non-color input. Codec byte ceilings apply to encoding. | [JPEG restrictions][jpeg-test], [Web routing][web-routing-test], [lossless RGBA WebP test][texture-targets], [CLI readback][cli-textures] | Supported encoder targets. Lossy WebP output is out of profile and inapplicable to the codec target list. |
| Raster resizing and mip filtering | Can inspect source dimensions before passthrough | Filters in linear light for sRGB, weights opacity with premultiplied alpha and renormalizes normal vectors. KTX2 aligns the base to blocks. | Compatible encoded images pass to the target writer | Incompatible use on an image that needs resizing fails. The codec budgets simultaneous pixel buffers. | [Downscaling and mixed usage][texture-targets], [sRGB, opacity and mip tests][ktx2-tests], [postprocess usage classification][transcode-tests], [CLI size cap][cli-textures] | Supported usage-aware filtering |

### BVH and robotics

GLB and USDZ readback tests measure sampled joint positions for BVH and static geometry for the
robotics formats. Native BVH, URDF and MJCF export are inapplicable to the registered writer set.
[BVH guide](bvh.md) · [URDF guide](urdf.md) · [MJCF guide](mjcf.md) ·
[Registered writers](support-matrix.md#export)

| Standard / Clause / Extension | Import | IR / Eval / Postprocess | Export | Strict / Lenient Behavior & Diagnostic Code | Evidence (Test / Oracle) | Gap / Priority |
| --- | --- | --- | --- | --- | --- | --- |
| BVH hierarchy, offsets and end sites | Joint tree and optional multiple roots | Local offsets and end-site nodes. Source length unit stays unspecified. | See motion conversion | Duplicate names fail Strict and stay distinct by ID in Lenient with `bvh.duplicate_joint_name`. Depth and malformed hierarchy are hard errors. | [Format reference][bvh-spec], [hierarchy, name and depth cases][bvh-tests] | Supported hierarchy subset |
| BVH channel layouts and motion | Three rotation channels with optional three translations, six intrinsic Euler orders, frame count and frame time | Local translation and ordered Euler tracks in seconds | GLB and USDZ lower eligible motion to quaternions | Lenient falls back to 30 fps with `bvh.invalid_frame_time` or retains complete rows with `bvh.truncated_frames`. Unsupported layouts fail as `InvalidData` in both modes. Simultaneous multi-axis lowering reports `gltf.animation_euler` or `usd.animation_euler` on export. | [Channel, motion and mode tests][bvh-tests], [sampled world motion and writer diagnostics][robotics-roundtrip] | Supported layout subset |
| URDF links, joints and inertial fields | Link tree, joint origin and type, axis/limits and inertial data | `+Z` up, meters, static poses and joint/inertia metadata | Static geometry only | Missing endpoints, multiple roots and cycles fail in both modes. | [ROS reference parser][urdf-spec], [joint modes and graph tests][urdf-tests], [GLB/USDZ geometry tests][robotics-roundtrip] | Supported hierarchy and authored kinematic data |
| URDF visual/collision and `package://` assets | Meshes through registered readers, simple primitives, named/inline visual materials and textures | Local transforms, authored scale and static mesh placements | Static geometry converts to GLB and USDZ | Unavailable nested mesh readers use `urdf.mesh_format`. Undefined named materials use `urdf.material`. Package escapes and backend denials fail in both modes. | [Geometry, package paths and mode cases][urdf-tests], [material recovery][urdf-geometry], [geometry readback][robotics-roundtrip] | Supported visualization subset |
| URDF simulation interfaces | — | Runtime joint solving and ROS control are outside the metadata projection | — | Dedicated simulation diagnostics are inapplicable. The reader builds links, authored joint fields and geometry. | [URDF projection entry][urdf-projection], [joint metadata cases][urdf-tests] | Out of profile |
| MJCF includes, compiler attributes and defaults | Confined includes, inherited default classes, `childclass`, directory settings and supported local orientations | Authored static body transforms | Static geometry converts to GLB and USDZ | Malformed transforms, include cycles, invalid wrappers, bad default references and exceeded limits fail in both modes. | [MuJoCo XML reference][mjcf-spec], [defaults, includes and limits][mjcf-tests], [geometry readback][robotics-roundtrip] | Supported static subset |
| MJCF geoms, appearance and file assets | Group filters, primitive geoms, `fromto`, supported mesh files, materials and file-backed 2D/single-image cube textures | Tessellated geometry, local poses and projected texture bindings | Static geometry converts to GLB and USDZ | Inline/proprietary or unavailable mesh formats use `mjcf.mesh_format`. Missing mesh declarations use `mjcf.mesh_reference`. Unsupported geoms and mesh fitting use `mjcf.geom_type` and `mjcf.geom_mesh_fit`. | [Geometry and asset cases][mjcf-tests], [geometry type handling][mjcf-visuals], [readback][robotics-roundtrip] | Supported scene subset |
| MJCF joints, cameras and lights | Authored joint type/axis/range, perspective/orthographic cameras, active directional/point/spot lights | Joint parameters as metadata and fixed authored optic placements | — | Unsupported selected light types use `mjcf.light_type`. Diagnostics for simulation, dynamic tracking and sensor evaluation are inapplicable to static projection. | [Projection cases][mjcf-tests], [authored pose and light handling][mjcf-visuals] | Supported static subset. Dynamic simulation and tracking are out of profile. |
| MJCF procedural, multi-face cube and skybox texture workflows | File-backed 2D/single-image cube bindings enter the supported asset path | — | — | A referenced unsupported texture fails Strict and causes `mjcf.texture` in Lenient. The path is inapplicable to unreferenced textures or skipped images. | [Texture-selection recovery][mjcf-assets] | Out of profile. Dedicated mode fixtures for these workflows are unverified. |

### OBJ, PLY and STL

[OBJ guide](obj.md) · [PLY guide](ply.md) · [STL guide](stl.md)

| Standard / Clause / Extension | Import | IR / Eval / Postprocess | Export | Strict / Lenient Behavior & Diagnostic Code | Evidence (Test / Oracle) | Gap / Priority |
| --- | --- | --- | --- | --- | --- | --- |
| OBJ objects, groups and indexed geometry | Points, lines and polygons, with relative indices and smoothing | Independent corner normals and UVs, and group ranges | Writes supported flat geometry and corner streams | Lenient can fill incomplete channels with `obj.partial_normal_channel` and `obj.partial_texcoord_channel`. | [Index, group and channel cases][obj-tests], [OBJ and MTL sink round trip][mesh-export] | Supported geometry subset |
| OBJ free-form statements | — | — | — | Strict rejects an unsupported statement. Lenient skips it with `obj.unsupported_statement`. | [OBJ statement dispatch][obj-statements], [Wavefront reference][obj-spec] | Out of profile. Dedicated curve/surface fixtures are unverified. |
| MTL appearance and sidecars | Common Phong and supported PBR properties with material and texture references | Typed values and binding roles | File/sink export can write MTL and supported image sidecars | Missing images use `obj.mtl_missing_image` in eligible Lenient recovery or with the Strict missing-companion opt-in. Export without a suitable sidecar sink uses `obj.material_sidecars`. | [MTL factors, maps and companion tests][mtl-tests], [sidecar writeback][mesh-export], [writer sidecar loss][obj-sidecar-loss] | Supported appearance subset |
| PLY 1.0 header and geometry | ASCII and both binary byte orders. Points, polygons and triangle strips. | F64 positions, custom scalar attributes and known normal/color/UV streams, including corner UVs | ASCII or binary little-endian | Invalid row, scalar or list bounds fail. Eligible trailing data or undersized faces can be skipped in Lenient with `ply.trailing_data` or `ply.degenerate_face`. | [PLY reference][ply-spec], [header, binary, winding and property tests][ply-tests], [writeback][mesh-export] | Supported geometry subset |
| PLY unmodeled elements and list properties | Can validate and skip declared rows | — | — | Lenient skips with `ply.element_ignored` or `ply.list_ignored`. Strict rejects by default and has separate opt-ins that still warn. | [Mode and skip tests][ply-tests] | Out of profile for semantic projection |
| STL ASCII and binary | Named solids or little-endian fixed facets | Unindexed triangles and face normals | ASCII or binary F32 triangle facets | Lenient binary padding uses `stl-padding`. Lenient ASCII terminator recovery can use `stl-missing-endsolid` or `stl-endsolid-name`. Export narrowing uses `stl.precision`. | [STL reference][stl-spec], [container and mode tests][stl-tests], [writeback][mesh-export], [precision tests][gltf-export] | Supported triangle subset |
| STL vendor color conventions | Reads supported header/facet color conventions | Encoded color becomes material or face-domain data | STL output drops these appearance values | Import uses the explicit facet flag and complete `COLOR=` header when present. Export uses `stl.materials` or `stl.attributes` when the corresponding values would be lost. | [Header and channel-order cases][stl-tests], [export loss path][stl-export-loss] | Supported color import subset. STL appearance output is out of profile. |

## Baozi scene preparation

These operations apply to the scene after import. The destination writer applies its own
capability and loss rules. [Library and CLI overview](support-matrix.md#scene-preparation)

| Standard / Clause / Extension | Import | IR / Eval / Postprocess | Export | Strict / Lenient Behavior & Diagnostic Code | Evidence (Test / Oracle) | Gap / Priority |
| --- | --- | --- | --- | --- | --- | --- |
| `Scene::fit_transform` | — | Computes a uniform scale and translation from base-pose geometry. Fits the longest side, with optional centering or grounding on the signed up axis (`+Y` when unspecified). | — | The convenience method returns `None` for empty geometry, an invalid extent or an unrepresentable fit. | [`scene_fit` tests][scene-fit-tests] | Base-pose query |
| `NormalizeScene` with `RootTransform` | — | Fits with a shared root transform. Keeps the mesh, skin and animation data and camera and light attachments. The library pass divides declared meters per unit by the fit scale and scales authored optics lengths with the geometry. | CLI flags `--center`, `--ground` and `--normalize-extent` apply a root transform, with optional resizing in the output units. | Import and export modes are inapplicable to the pass. Invalid fits and cancellation return postprocess errors. | [Root, optics and grounding tests][normalize-tests], [PLY, 3MF and GLB CLI readback][cli-normalize-tests] | Root-transform mode |
| `NormalizeScene` with `BakeGeometry` | — | Bakes eligible static placements into geometry. | Baked geometry enters the selected writer. | Skinned or animated inputs and unrepresentable transforms fail the pass. The tests also check rollback on failure. | [Geometry bake and rollback tests][normalize-tests] | Static geometry only |
| `bake_frame` and `SceneEvaluator` baking | — | The helper samples a selected clip in seconds. The evaluator can bake a sampled pose, a clip sample or the rest pose. Static output materializes supported skins and morphs, keeps sampled node visibility and removes the sampled scene's animation/deformer bindings. The helper evaluates node constraints when VRM is enabled. | `convert --bake-frame` uses the first clip or the rest pose and prepares deformed corner-domain directions for the bake. | Library failures use `EvalError`, including output limit and cancellation errors from `bake_pose_with`. Deformed directions need eligible vertex frames by default. Pointer properties other than node visibility stay at their authored values. | [`bake` evaluator tests][eval-bake-tests], [CLI bake and readback tests][cli-bake-tests], [library contract][eval-bake-api] | Static pose projection |

## Deferred file families

| Standard / Clause / Extension | Import | IR / Eval / Postprocess | Export | Strict / Lenient Behavior & Diagnostic Code | Evidence (Test / Oracle) | Gap / Priority |
| --- | --- | --- | --- | --- | --- | --- |
| Gaussian splat `.splat`, `.spz` and 3DGS PLY | The registry has no splat reader. PLY can admit generic points with extra scalar properties. | Splat-specific semantics and rendering are outside the scene profile | — | Both modes return `UnknownFormat` when no reader recognizes the input. Generic PLY uses its element/property rules. A dedicated 3DGS PLY diagnostic is unverified. | [Built-in registry][format-registry], [generic registry error test][registry-miss], [PLY scalar cases][ply-tests] | P2 |
| MMD (PMD/PMX/VMD), Alembic, STEP/IGES B-Rep, 3DS, MD2 and LWO | No built-in reader | — | — | The registry returns `UnknownFormat` in either mode when no registered reader recognizes the input. A format-specific warning is inapplicable. | [Built-in reader registration][format-registry], [generic registry error test][registry-miss] | P2 |

[3mf-core]: https://github.com/3MFConsortium/spec_core/blob/997b385e06f3/3MF%20Core%20Specification.md
[3mf-export]: ../../crates/baozi-export-3mf/tests/threemf.rs
[3mf-import]: ../../crates/baozi-format-3mf/tests/threemf.rs
[3mf-materials]: https://github.com/3MFConsortium/spec_materials/blob/d4d42dd75ca0/3MF%20Materials%20Extension.md
[3mf-placements]: ../../crates/baozi-format-3mf/src/model.rs#L394
[3mf-production]: https://github.com/3MFConsortium/spec_production/blob/e7b7a5ab7051/3MF%20Production%20Extension.md
[3mf-property-loss]: ../../crates/baozi-format-3mf/src/surface.rs#L224
[3mf-required]: ../../crates/baozi-format-3mf/src/model.rs
[bvh-spec]: https://research.cs.wisc.edu/graphics/Courses/cs-838-1999/Jeff/BVH.html
[bvh-tests]: ../../crates/baozi-format-bvh/tests/import.rs
[cli-bake-tests]: ../../crates/baozi-cli/tests/bake_frame.rs
[cli-ktx2-test]: ../../crates/baozi-cli/tests/convert_textures.rs#L303
[cli-normalize-tests]: ../../crates/baozi-cli/tests/convert_normalize.rs
[cli-textures]: ../../crates/baozi-cli/tests/convert_textures.rs
[collada-animation]: ../../crates/baozi-format-collada/tests/animation.rs
[collada-appearance]: ../../crates/baozi-format-collada/tests/appearance.rs
[collada-conformance]: ../../tools/consumers/collada-conformance/tests/conformance.rs
[collada-controllers]: ../../crates/baozi-format-collada/tests/controllers.rs
[collada-document]: ../../crates/baozi-format-collada/tests/document.rs
[collada-effect]: ../../crates/baozi-format-collada/src/materials.rs#L156
[collada-geometry]: ../../crates/baozi-format-collada/tests/geometry.rs
[collada-projection]: ../../crates/baozi-format-collada/src/animation/output.rs#L137
[collada-spec]: https://www.khronos.org/collada/
[draco-decode]: ../../crates/baozi-draco/tests/decode.rs
[draco-header]: ../../crates/baozi-draco/src/header.rs#L15
[draco-limits]: ../../crates/baozi-draco/tests/resource_accounting.rs
[draco-spec]: https://google.github.io/draco/spec/
[draco-strips]: ../../crates/baozi-draco/tests/strip_topology.rs
[eval-animation]: ../../crates/baozi-eval/tests/animation.rs
[eval-bake-api]: ../../crates/baozi-eval/src/bake.rs
[eval-bake-tests]: ../../crates/baozi-eval/tests/bake.rs
[eval-deform]: ../../crates/baozi-eval/tests/deform.rs
[export-policy]: ../../crates/baozi-export/src/context.rs#L184
[facade]: ../../crates/baozi/Cargo.toml
[fbx-animation-layers]: ../../crates/baozi-format-fbx/tests/animation_layers.rs
[fbx-animation]: ../../crates/baozi-format-fbx/tests/animation.rs
[fbx-ascii]: ../../crates/baozi-format-fbx/tests/ascii.rs
[fbx-binary]: ../../crates/baozi-format-fbx/tests/binary.rs
[fbx-conformance]: ../../tools/consumers/fbx-conformance/tests/conformance.rs
[fbx-curve-tests]: ../../crates/baozi-format-fbx/tests/curve_profiles.rs
[fbx-curves]: ../../crates/baozi-format-fbx/src/animation/curve.rs
[fbx-deform-animation]: ../../crates/baozi-format-fbx/tests/deform_animation.rs
[fbx-deform]: ../../crates/baozi-format-fbx/tests/deform.rs
[fbx-geometry-dispatch]: ../../crates/baozi-format-fbx/src/scene.rs#L136
[fbx-geometry]: ../../crates/baozi-format-fbx/tests/geometry.rs
[fbx-hierarchy]: ../../crates/baozi-format-fbx/tests/hierarchy.rs
[fbx-legacy-shading]: ../../crates/baozi-format-fbx/src/materials/legacy.rs#L49
[fbx-material-oracle]: ../../tools/consumers/fbx-conformance/tests/materials.rs
[fbx-material-profiles]: ../../crates/baozi-format-fbx/tests/materials/profiles.rs
[fbx-materials]: ../../crates/baozi-format-fbx/tests/materials.rs
[fbx-oracle]: ../testing/fbx-oracle.md
[fbx-scale-oracle]: ../../tools/consumers/fbx-conformance/tests/scale_inheritance.rs
[fbx-scale]: ../../crates/baozi-format-fbx/tests/scale_inheritance.rs
[fbx-skin]: ../../crates/baozi-format-fbx/src/deform/skin.rs
[fbx-version]: ../../crates/baozi-format-fbx/src/tree.rs#L342
[format-registry]: ../../crates/baozi/src/formats/mod.rs
[gltf-basisu]: https://github.com/KhronosGroup/glTF/blob/da88a3bbbe168cc728eddf71fa5e1915cc2c0629/extensions/2.0/Khronos/KHR_texture_basisu/README.md
[gltf-compat]: ../../crates/baozi-format-gltf/tests/gltf/compatibility.rs
[gltf-compression]: ../../crates/baozi/tests/gltf_compression.rs
[gltf-core-mesh]: ../../crates/baozi-format-gltf/tests/gltf.rs#L133
[gltf-custom-import]: ../../crates/baozi-format-gltf/tests/extensions.rs
[gltf-deform-export]: ../../crates/baozi/tests/gltf_export.rs#L1077
[gltf-differential]: ../../tools/consumers/gltf-conformance/README.md
[gltf-validator]: https://github.com/KhronosGroup/glTF-Validator/releases/tag/2.0.0-dev.3.10
[gltf-diffuse]: https://github.com/KhronosGroup/glTF/blob/da88a3bbbe168cc728eddf71fa5e1915cc2c0629/extensions/2.0/Khronos/KHR_materials_diffuse_transmission/README.md
[gltf-draco]: ../../crates/baozi-format-gltf/tests/draco.rs
[gltf-export]: ../../crates/baozi/tests/gltf_export.rs
[gltf-extension-check]: ../../crates/baozi-format-gltf/src/lib.rs#L294
[gltf-extensions]: https://github.com/KhronosGroup/glTF/tree/da88a3bbbe168cc728eddf71fa5e1915cc2c0629/extensions/2.0/Khronos
[gltf-node-visibility]: https://github.com/KhronosGroup/glTF/tree/da88a3bbbe168cc728eddf71fa5e1915cc2c0629/extensions/2.0/Khronos/KHR_node_visibility
[gltf-extras]: ../../crates/baozi/tests/gltf_export.rs#L958
[gltf-extrema]: ../../crates/baozi-format-gltf/src/accessor/decode.rs#L274
[gltf-instancing]: ../../crates/baozi-format-gltf/tests/instancing.rs
[gltf-interactivity]: https://github.com/KhronosGroup/glTF/blob/da88a3bbbe168cc728eddf71fa5e1915cc2c0629/extensions/2.0/Khronos/KHR_interactivity/Specification.adoc
[gltf-khr-meshopt]: https://github.com/KhronosGroup/glTF/blob/da88a3bbbe168cc728eddf71fa5e1915cc2c0629/extensions/2.0/Khronos/KHR_meshopt_compression/README.md
[gltf-losses]: ../../crates/baozi/tests/gltf_export_losses.rs
[gltf-material-export]: ../../crates/baozi-export-gltf/src/appearance/tests.rs
[gltf-material-import]: ../../crates/baozi-format-gltf/tests/gltf/materials.rs
[gltf-spec-gloss-export]: ../../crates/baozi/tests/gltf_export/spec_gloss.rs
[gltf-mesh]: ../../crates/baozi-format-gltf/tests/gltf/mesh.rs
[gltf-meshopt]: ../../crates/baozi-format-gltf/tests/meshopt.rs
[gltf-modern-materials]: ../../crates/baozi-export-gltf/tests/gltf_modern_materials.rs
[gltf-modern]: ../../crates/baozi/tests/gltf_modern_textures.rs
[gltf-normalization]: ../../tools/consumers/gltf-conformance/tests/differential/normalization.rs
[gltf-optics-export]: ../../crates/baozi/tests/gltf_export.rs#L990
[gltf-pbr-export]: ../../crates/baozi/tests/gltf_export.rs#L1196
[gltf-pointer-export]: ../../crates/baozi-export-gltf/tests/gltf_animation_pointer.rs
[gltf-pointer-import]: ../../crates/baozi-format-gltf/tests/animation_pointer.rs
[gltf-polygons]: ../../crates/baozi/tests/gltf_export.rs#L647
[gltf-provenance]: ../../crates/baozi/tests/gltf_provenance.rs
[gltf-registry]: https://github.com/KhronosGroup/glTF/blob/da88a3bbbe168cc728eddf71fa5e1915cc2c0629/extensions/README.md
[gltf-required-tests]: ../../crates/baozi-format-gltf/tests/extensions.rs
[gltf-samples]: ../../tools/consumers/gltf-conformance/tests/differential/khronos.rs
[gltf-scene]: ../../crates/baozi-format-gltf/tests/gltf/scene.rs
[gltf-selection-default]: ../../crates/baozi-format-gltf/tests/gltf.rs#L19
[gltf-selection]: ../../tools/consumers/gltf-conformance/tests/differential/selection.rs
[gltf-spec]: https://registry.khronos.org/glTF/specs/2.0/glTF-2.0.html
[gltf-storage]: ../../crates/baozi/tests/gltf_export.rs#L359
[gltf-variants]: ../../crates/baozi-format-gltf/tests/variants.rs
[gltf-xmp-export]: ../../crates/baozi/tests/gltf_xmp.rs
[gltf-xmp-import]: ../../crates/baozi-format-gltf/tests/xmp.rs
[image-codec]: ../../crates/baozi-image-codec/README.md
[image-decode]: ../../crates/baozi-image-codec/src/decode.rs#L272
[import-recovery]: ../../crates/baozi-import/src/context.rs#L383
[jpeg-test]: ../../crates/baozi-image-codec/tests/texture_targets.rs#L82
[ktx2-spec]: https://registry.khronos.org/KTX/specs/2.0/ktxspec.v2.html
[ktx2-tests]: ../../crates/baozi-image-codec/src/ktx2/tests.rs
[ktx2-zstd-test]: ../../crates/baozi-image-codec/src/ktx2/tests.rs#L167
[materialx-spec]: https://materialx.org/Specification.html
[maturity]: ../adr/0011-format-support-tiers-and-compatibility-charter.md
[mesh-export]: ../../crates/baozi/tests/export_roundtrip.rs
[mjcf-assets]: ../../crates/baozi-format-robotics/src/mjcf/assets.rs#L297
[mjcf-spec]: https://mujoco.readthedocs.io/en/stable/XMLreference.html
[mjcf-tests]: ../../crates/baozi-format-robotics/tests/mjcf.rs
[mjcf-visuals]: ../../crates/baozi-format-robotics/src/mjcf/visuals.rs
[mtl-tests]: ../../crates/baozi/tests/formats/mtl.rs
[normalize-tests]: ../../crates/baozi-postprocess/tests/normalize.rs
[obj-sidecar-loss]: ../../crates/baozi-export/src/formats/obj/mtl.rs#L47
[obj-spec]: https://www.loc.gov/preservation/digital/formats/fdd/fdd000507.shtml
[obj-statements]: ../../crates/baozi-format-mesh/src/obj/parser.rs#L306
[obj-tests]: ../../crates/baozi/tests/formats/obj.rs
[ply-spec]: https://www.loc.gov/preservation/digital/formats/fdd/fdd000501.shtml
[ply-tests]: ../../crates/baozi/tests/formats/ply.rs
[registry-miss]: ../../crates/baozi-import/tests/import.rs#L109
[robotics-roundtrip]: ../../crates/baozi/tests/motion_robotics_roundtrip.rs
[scene-fit-tests]: ../../crates/baozi-core/tests/scene_fit.rs
[stl-export-loss]: ../../crates/baozi-export/src/formats/stl.rs#L214
[stl-spec]: https://www.loc.gov/preservation/digital/formats/fdd/fdd000504.shtml
[stl-tests]: ../../crates/baozi/tests/formats/stl.rs
[support-matrix]: support-matrix.md
[texture-oracle]: ../testing/texture-oracle.md
[texture-targets]: ../../crates/baozi-image-codec/tests/texture_targets.rs
[threat]: ../security/parser-threat-model.md
[transcode-tests]: ../../crates/baozi-postprocess/tests/transcode_images.rs
[urdf-geometry]: ../../crates/baozi-format-robotics/src/urdf/geometry.rs
[urdf-projection]: ../../crates/baozi-format-robotics/src/urdf.rs
[urdf-spec]: https://github.com/ros/urdfdom
[urdf-tests]: ../../crates/baozi-format-robotics/tests/urdf.rs
[usd-adr]: ../adr/0051-usd-runtime-profile.md
[usd-blend]: ../../crates/baozi-format-usd/tests/blendshapes.rs
[usd-clips]: https://openusd.org/release/api/_usd__page__value_clips.html
[usd-compose-layers]: ../../crates/baozi-format-usd/src/compose/layers.rs
[usd-compose-losses]: ../../crates/baozi-format-usd/tests/composition.rs#L211
[usd-compose-precedence]: ../../crates/baozi-format-usd/tests/composition.rs#L93
[usd-compose-stack]: ../../crates/baozi-format-usd/src/compose/stack.rs
[usd-compose-sublayers]: ../../crates/baozi-format-usd/tests/composition.rs#L30
[usd-compose]: ../../crates/baozi-format-usd/tests/composition.rs
[usd-crate]: https://github.com/PixarAnimationStudios/OpenUSD/blob/363a7c8da8d1937072a5f0989e91faf72eb1fa76/pxr/usd/sdf/crateFile.cpp
[usd-display-glb]: ../../crates/baozi-export-usd/tests/display_glb.rs
[usd-export-materials]: ../../crates/baozi-export-usd/src/materials/tests.rs
[usd-export]: ../../crates/baozi-export-usd/tests/usd.rs
[usd-geom-spec]: https://github.com/PixarAnimationStudios/OpenUSD/blob/363a7c8da8d1937072a5f0989e91faf72eb1fa76/pxr/usd/usdGeom/schema.usda
[usd-implicit]: ../../crates/baozi-format-usd/tests/implicit_geometry.rs
[usd-instancing-glb]: ../../tools/consumers/render-wgpu/tests/render_usd_instancing.rs#L34
[usd-instancing-loss]: ../../crates/baozi-export-usd/src/project.rs#L154
[usd-instancing]: ../../crates/baozi-format-usd/tests/point_instancer.rs
[usd-lights-export]: ../../crates/baozi-export-usd/src/visuals.rs
[usd-material]: ../../crates/baozi-format-usd/src/material/tests.rs
[usd-materialx]: ../../crates/baozi-format-usd/tests/materialx.rs
[usd-mesh]: ../../crates/baozi-format-usd/src/mesh/tests.rs
[usd-oracle-tests]: ../../tools/consumers/assets/tests/usd_oracle.rs
[usd-oracle]: ../testing/usd-oracle.md
[usd-preview]: https://openusd.org/release/spec_usdpreviewsurface.html
[usd-skel]: ../../crates/baozi-format-usd/tests/skel.rs
[usd-tests]: ../../crates/baozi-format-usd/tests/usd.rs
[usd-visual]: ../../crates/baozi-format-usd/tests/visual_projection.rs
[usd-xforms]: ../../crates/baozi-format-usd/tests/xform.rs
[usda-tests]: ../../crates/baozi-format-usd/src/usda/tests.rs
[usdc-tests]: ../../crates/baozi-format-usd/src/usdc/tests.rs
[usdc-version-gate]: ../../crates/baozi-format-usd/src/usdc/structure.rs#L30
[usdc-versions]: ../../crates/baozi-format-usd/src/usdc/versions.rs
[usdz-spec]: https://openusd.org/release/spec_usdz.html
[usdz-tests]: ../../crates/baozi-format-usd/tests/usdz.rs
[vrm-constraint]: https://github.com/vrm-c/vrm-specification/blob/94e82dd346fa6cf0337c4421728640e5252dd38e/specification/VRMC_node_constraint-1.0/README.md
[vrm-core]: ../../crates/baozi-core/tests/vrm.rs
[vrm-eval]: ../../crates/baozi-eval/tests/constraints.rs
[vrm-export]: ../../crates/baozi/tests/gltf_export.rs#L1827
[vrm-import]: ../../crates/baozi-format-gltf/tests/vrm.rs
[vrm-material-remap]: ../../crates/baozi-postprocess/tests/postprocess/appearance_optimization.rs
[vrm-mtoon]: https://github.com/vrm-c/vrm-specification/blob/94e82dd346fa6cf0337c4421728640e5252dd38e/specification/VRMC_materials_mtoon-1.0/README.md
[vrm-spring-eval]: ../../crates/baozi-eval/tests/spring_bone.rs
[vrm-spring]: https://github.com/vrm-c/vrm-specification/blob/94e82dd346fa6cf0337c4421728640e5252dd38e/specification/VRMC_springBone-1.0/README.md
[vrm0-export-loss]: ../../crates/baozi/tests/gltf_export_losses.rs#L267
[vrm0-import]: ../../crates/baozi-format-gltf/tests/vrm/v0.rs
[vrm0-material-recovery]: ../../crates/baozi-format-gltf/src/vrm/v0_materials.rs
[vrm0-recovery]: ../../crates/baozi-format-gltf/src/vrm/v0.rs
[vrm0]: https://github.com/vrm-c/vrm-specification/blob/94e82dd346fa6cf0337c4421728640e5252dd38e/specification/0.0/README.md
[vrm1]: https://github.com/vrm-c/vrm-specification/blob/94e82dd346fa6cf0337c4421728640e5252dd38e/specification/VRMC_vrm-1.0/README.md
[web-routing-test]: ../../crates/baozi-image-codec/tests/texture_targets.rs#L50
