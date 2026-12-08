# OpenUSD runtime profile

Enable `baozi/format-usd` or register `baozi_format_usd::UsdImporter`. It opens USDA 1.0,
USDC Crate 0.8 through 0.11, and USDZ packages with a USDA or USDC root. A `.usd` file can contain either
layer encoding. USDZ entries are stored, unencrypted, and aligned to 64 bytes. The first file
in the archive supplies the stage.

```sh
baozi inspect asset.usdz --strict
baozi inspect asset.usda --deps --json
baozi convert asset.usdc scene.glb --strict --loss-policy lenient
```

## Geometry and animation

The stage's up axis and scale carry into `SceneSpace`. With neither field authored, OpenUSD's
Y-up and centimeter defaults apply. The importer retains triangles, polygons, corner orientation,
authored normals, named UV sets, and display color and opacity. Faces designated as holes are
omitted from the draw geometry. Material subsets split a mesh into primitives and remap attributes
in their original domains. `Cube`, `Sphere`, `Cylinder`, `Cylinder_1`, `Cone`, `Capsule`,
and `Capsule_1` tessellate to triangles with generated normals and UVs. The importer applies
schema defaults, axis and dimension opinions, winding, double-sided state, and display color
and opacity. Animated dimensions use the static mesh loss policy (`usd.mesh_time_samples`).
[Implicit geometry tests](../../crates/baozi-format-usd/tests/implicit_geometry.rs)

Ordered transform stacks retain translations, axis and Euler rotations, quaternion orientation,
scales, affine matrices, inverse pivot ops, and reset semantics. Transform time samples are rebased
from time codes to seconds. An invisible prim hides descendant renderables even across transform
resets. The transform and skeleton hierarchy remains available. Animated visibility is rejected
in Strict mode. Lenient emits `usd.visibility_animation` and uses the default-time visibility.

Camera projections and supported distant, point, and rectangular emitters are retained. An
omitted `DistantLight` intensity and angular diameter use the schema defaults (`50000` and
`0.53` degrees). Baozi cannot retain a nonzero angular diameter or a finite sphere or disk
shape. Strict reports the loss. Lenient approximates these shapes with a directional or point
light, respectively. An explicitly authored angle of zero represents a hard directional light.

UsdSkel import supports inherited skeleton bindings, rest and bind transforms, remapped joint
lists, geometry bind transforms, linear skinning, and sampled joint TRS. Sparse and dense
blend shapes retain position and normal offsets and map animation weights into mesh target
order. In-between shapes are outside the runtime profile. Use `baozi-eval` to evaluate
the scene and vertex-domain streams. The renderer's preparation pipeline unifies corner attributes
before evaluating vertex normals. [Pixar deformation oracle](../testing/usd-oracle.md)

Static `PointInstancer` prims collect placements into batches that share prototype meshes.
Each placement applies the prototype's local transforms, then its authored scale, quaternion
orientation, and position. `invisibleIds` filters the batch by authored IDs or source row if
`ids` is absent or empty. Nonempty `inactiveIds` list opinions are outside the static profile.
Supported batches with TRS placements can round-trip through glTF's
`EXT_mesh_gpu_instancing`. A placement with shear retains its affine matrix in the scene.

## Materials and composition

`UsdPreviewSurface` supports metallic-roughness and specular workflows. `UsdUVTexture`,
`UsdPrimvarReader_float2`, and `UsdTransform2d` resolve supported texture channels, UV sets,
address modes, and transforms. Image bytes use the namespace of the layer that declares the
asset. `inspect --deps` reports paths declared by the root layer of a standalone file. USDZ members
remain in the package namespace.

MaterialX Standard Surface and USD Preview Surface terminals support image, texture coordinate,
place2d, normal map, multiply, and constant nodes where their results fit Baozi's material model.
Standard Surface also projects supported clearcoat, sheen, specular, IOR, transmission, and
emission inputs. Unsupported shading operations follow the import mode's loss policy.
The MaterialX 1.39.3 defaults distinguish unconnected image coordinates (UV0) from
unconnected `ND_place2d_vector2` coordinates (the constant `(0, 0)`). An authored normal
map space other than `"tangent"` is unsupported.

Use `CustomPropertiesOptions::CaptureAll` to retain unconsumed custom attributes and
constant primvars under `usd.custom` on nodes, meshes, and materials. A non-constant primvar
is not captured unless it is explicitly `custom`. Captured values use `MetadataValue` scalars,
vectors, or arrays. A prefix allowlist matches the authored
property name, including the `primvars:` namespace. Captured entries and payloads count
toward the same import-wide limits as the other supported DCC formats.

The importer composes sublayers, inherits, selected variants, references, payloads and specializes
before projecting prims. Stronger opinions override weaker ones, and an `over` can contribute
to an authored definition from another layer or arc. Multiple and nested variant sets can use
selections from a stronger layer. External arcs, including arcs contributed by a sublayer,
resolve in their declaring layer's namespace. Cycles fail in both modes. Import limits also
cap composition depth, referenced file admissions, expanded prims and decoded bytes.

Relocates, value clips and non-identity `LayerOffset` report `usd.composition`. The reader accepts
Crate 0.9 time codes, 0.10 path expression strings and 0.11 relocation records. Crate 0.12 and later
versions are rejected at the container boundary. Dual-quaternion skinning, animated matrix ops and
procedural prim types are outside the runtime profile.
[Composition and diagnostic tests](../../crates/baozi-format-usd/tests/composition.rs)
Subdivision output is the authored control cage in Lenient mode, with a diagnostic.

## Export

Enable `baozi/export-usd` or register `UsdExporter` from `baozi-export-usd` directly.
The `.usda`, `.usdc`, and `.usdz` extensions select the encoding. All three preserve the authored
length unit and normalize the stage to OpenUSD's right-handed Y-up or Z-up coordinate system.
Standalone layers use sibling PNG/JPEG textures. USDZ stores an aligned `scene.usdc` first and
includes its textures in the package.

```sh
baozi convert model.glb model.usdz --texture-format png --loss-policy lenient
```

The exporter writes mesh faces and material subsets, selected UsdPreviewSurface graphs,
cameras and supported lights, joint and blend shape deformation, and one timeline with
linear or spherical interpolation. Losses such as unsupported topology, extra clips,
nonlinear interpolation, or narrowing `point3f` and joint `half3` values reject in Strict
mode and are diagnosed in Lenient mode. Lenient omits faceless parts with points from skin or
blend shape placements so their extra point rows cannot affect deformation on the surfaces.

## Verification

The shared import budget covers compressed table decoding, typed arrays, scene projection, and
dependencies. Both modes enforce structural limits, lexical confinement, and cancellation.
Cross-encoding tests exercise scene equality and animated bounds. Headless tests compare draw IDs
and shaded pixels through Strict GLB readback. GLB export can report separate representation losses
for source precision, polygons, units, or animation target types. [Runtime profile decision](../adr/0051-usd-runtime-profile.md)
