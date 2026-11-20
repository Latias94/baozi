# Coordinate and Render Conventions

This document summarizes the implementation-facing conventions from ADR 0008, ADR 0012, and ADR 0013.

## Raw Import

Baozi preserves source coordinates by default.

Importers should record source metadata when known:

- handedness
- up axis
- front axis
- unit scale to meters
- UV origin
- winding convention

Each authored Tangent attribute records its own construction convention and handedness encoding.
Those facts are independent of Scene space and of other Tangent streams on the same primitive.

Importers must not silently convert coordinate systems, flip UVs, flip winding, or change units for renderer convenience.

## Normalized Target

The default normalized target for explicit post-processing is:

- right-handed coordinates
- Y-up
- negative Z front
- meters
- counter-clockwise front faces unless target options say otherwise

Matrices always use column vectors, and authored node transforms always map local coordinates to
the parent. TRS means `T * R * S`. These are fixed API semantics rather than conversion options;
other matrix domains define their own source and destination spaces.

`TargetSpace::try_new` validates all five target facts. `convert_scene_space` performs the explicit
conversion. Unknown source facts require `SpaceConversionOptions::source_assumptions`; assumptions
cannot override declared facts. The report records fields actually filled from assumptions.
Normalization remains a post-process decision rather than a parser side effect.

## UV Origin

Raw scenes record source UV origin when known.

Texture coordinates are not flipped during import. Coordinate conversion preserves the UV origin.
A caller needing another origin must perform an explicit separately supported conversion; no public
`FlipUvs` operation is currently provided.

## Winding

Raw scenes preserve source winding when possible.

Coordinate conversion reverses triangle index lanes and all Corner attribute lanes together when
the basis determinant and independent winding convention require it. Vertex and Face identities
retain their order. A nonempty polygon/strip/fan requiring reversal must first be lowered through
an implemented operation; conversion returns a typed capability error otherwise.

## Tangents and Normal Maps

Generated tangents store handedness in tangent `w`.

The tangent construction algorithm and bitangent reconstruction encoding are independent source
facts. A known encoding does not imply a known algorithm. Declaring MikkTSpace still requires
`SignInW`. Each Tangent descriptor owns both facts, with explicit unknown values when needed. The
[glTF specification](https://registry.khronos.org/glTF/specs/2.0/glTF-2.0.html#meshes) defines
`SignInW` for authored tangents, so glTF imports declare it on each Tangent while leaving construction
unknown. glTF also declares an upper-left UV origin. Import does not generate tangents or flip UVs.

glTF's asset front is positive Z, as defined in its
[coordinate-system contract](https://registry.khronos.org/glTF/specs/2.0/glTF-2.0.html#coordinate-system-and-units).
Import preserves that source fact. A camera's local negative-Z viewing direction is carried by its
intrinsic axes and does not redefine the asset front. Converting glTF to the standard negative-Z-front
target explicitly rotates its X/Z basis; the offline consumer's left-handed centimeter target
instead reflects Z and scales positions by 100.

Normal maps are data textures:

- no sRGB conversion
- no implicit green-channel flip
- normal map convention metadata should be recorded when known

Coordinate conversion transports normals and tangent directions by the signed basis permutation.
It multiplies tangent `w` by the basis determinant when the encoding is `SignInW`; it does not
normalize authored vectors or alter the tangent-generation declaration. A reflection with an
unhandled present tangent encoding returns a typed capability error.

`generate_tangents` selects one Vertex or Corner Normal field and a Vertex or Corner Texcoord
set explicitly, then generates dense Corner F32x4 or F64x4 values, retaining the widest selected
dependency or replaced-field width. The direct function requires TriangleList; selected triangle
preparation can lower polygons/strips/fans and generate fields in one transaction. Its
`TriangleUvDerivative` convention uses per-triangle UV derivatives and Gram-Schmidt projection,
without cross-face welding or averaging. It does not claim MikkTSpace compatibility. Existing
Tangents are preserved by default; explicit replacement requires a single authored stream.
Degenerate geometry/UV/frame, mixed triangle handedness and any authored morph delta on the target
reject without replacing the Scene. See the
[algorithm and numeric profile](../research/2026-11-01-tangent-generation-algorithm.md).

## Units

Raw scenes preserve source unit metadata when known.

The normalized unit target is meters. Unitless formats such as STL and OBJ remain unitless unless the caller supplies an option or a format sidecar provides units.

## Cameras, Lights, and Animation

Coordinate normalization must apply consistently to:

- mesh positions and normals
- node transforms
- cameras
- lights
- skeleton bind poses
- animation channels
- morph targets

If a post-process step cannot update a feature correctly, it must diagnose or reject that scene rather than silently producing inconsistent output.

Skin inverse binds and optional corrections use `H M H^-1`, with `H = diag(sQ, 1)`.
Dense and sparse Position morph deltas use `sQ`; Normal and Tangent deltas use `Q`.
Sparse omissions, explicit entries, target identities, influence rows, and morph weights remain unchanged.

Animation translation values and cubic derivatives use `sQ`. Scale values and derivatives
permute axes without sign changes. Quaternion samples and arbitrary cubic derivatives use
`(det(Q) Q xyz, w)`. This linear map preserves `q/-q`, zero/nonunit derivatives, and scalar bits
except for the declared permutation, sign, and unit arithmetic. No normalization or quaternion
sign canonicalization occurs. Names, source order, f64 key times/time domains, and interpolation
and extrapolation declarations remain unchanged.

Camera and light definitions carry complete intrinsic `LocalAxes`. With reference-to-node map
`B = [right, up, -forward]`, conversion applies `B' = Q B`, preserving all 48 signed permutations
and leaving the node hierarchy and attachments unchanged. Camera clipping distances and orthographic
half-extents scale by `s` at F64. Point/spot ranges scale at F32. FOV, aspect, cone angles, tint, and
photometric intensity keep their bits. Projection ordering must remain valid in the retained values.

Supplemental material thickness is a nonnegative Scene-unit length; a Displacement binding's
strength is a signed Scene-unit length. Both scale by the positive unit ratio `s`, using a binary64
intermediate and one checked binary32 rounding. Reflection does not add a displacement sign.
Signed zeros and representable subnormals are preserved; overflow and nonzero underflow to zero
return a typed material/binding error. Other factors, binding values, names, and source keys retain
their bits and presence. Converted appearance rows share the original encoded-image and text
payload owners; if no row values change bits, the row owner is shared as well.

Texture bindings select a direct UV set index. Coordinate conversion preserves that index and the
UV transform; reads resolve the chosen Vertex or Corner stream explicitly. Generated spatial
coordinate-source variants are absent from the current model.

Only defined spatial semantics are transformed. Custom values retain their scalar bits, and a
winding reversal remaps their Corner tuples with the rest of the primitive.

Length conversion defaults to `LengthRounding::Exact`. The product with the resolved F64 unit
ratio must fit the component's retained width. `LengthRounding::Allow` accepts independent
rounding, which can shift world placement when local positions and translations nearly cancel.
A typed numeric rejection preserves the original Scene and identifies the
skin correction, inverse-bind matrix, morph delta/tuple, animation channel/stream/key, camera/light
definition, material, binding, node, or geometry field before retained output admission.
Winding-only and declaration-only
edits share deformation and animation storage.
