# Coordinate and Render Conventions

`SceneSpace` records handedness, signed up/front axes, unit scale in meters, front-face winding
and UV origin when known. `SceneSpace::GLTF` uses a right-handed frame, +Y up, +Z at the asset front,
meters, counter-clockwise fronts and a top-left UV origin. The wgpu target uses a right-handed,
negative-Z-front asset frame and top-left UVs.

Use `ConvertSpace` or `Pipeline::with_target_space` to make basis and unit conversion explicit.
Conversion applies to geometry, winding, node placement, animation, inverse binds, cameras,
light distances and UV-dependent attributes. Camera and light right/up/forward directions
remain independent of their placing node and track basis changes through `LocalAxes`.

Matrices are column-major and act on column vectors. Local TRS composes as `T * R * S`.
World composition multiplies a parent's world transform by its child's local transform.
`FlipUVs` changes the UV origin and keeps texture transforms and tangent handedness consistent.
