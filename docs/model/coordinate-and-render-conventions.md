# Coordinate and Render Conventions

`SceneSpace` records handedness, signed up/front axes, unit scale in meters, front-face winding
and UV origin when known. `SceneSpace::GLTF` uses a right-handed frame, +Y up, +Z at the asset front,
meters, counter-clockwise fronts and a top-left UV origin. The wgpu target uses a right-handed,
negative-Z-front asset frame and top-left UVs.

Use `ConvertSpace` or `Pipeline::with_target_space` to make basis and unit conversion explicit.
Conversion applies to geometry, winding, node placement, animation, inverse binds, cameras,
light distances and UV-dependent attributes. Camera and light right/up/forward directions
remain independent of their placing node and track basis changes through `LocalAxes`.

Front-face winding describes the projected order of the corners for the target's conventional
view. Conversion reverses the corners when the source and target front-face orders differ.
Geometry passes account for both winding and basis handedness when interpreting a cross product.
Conversion inherits an unspecified source convention from the target without moving geometry for
that convention. Direction generation uses right-handed and counter-clockwise defaults for unset
fields. Set both source fields explicitly when comparing generation before and after conversion.

Matrices are column-major and act on column vectors. Local TRS composes as `T * R * S`.
World composition multiplies a parent's world transform by its child's local transform.

Signed tangent frames use `B = w * cross(N, T)`, where `B` points toward the top of the
texture image. This is `-dP/dv` for top-left UV origins and `+dP/dv` for bottom-left origins,
after orthogonalizing the frame. `TangentBasis::MikkTSpace(uv_set)` records the UV set
that generated the frame. `SignInW` keeps the same sign convention without a UV set.
Spatial reflections and actual UV mirroring reverse `w`. Changing UV origin with `ConvertSpace`
or `FlipUVs` re-parameterizes V and conjugates texture transforms without moving texels on the
surface. It leaves signed tangents, explicit bitangents and anisotropy rotation unchanged.
Tangent generation and `FlipUVs` interpret an unspecified UV origin as top-left and record the
resulting origin when they update the scene.
