# URDF

Enable `baozi/format-urdf` or the default `all-formats` feature set. With the standalone
`baozi-format-robotics` crate, enable `urdf` and register `UrdfImporter`. The importer
recognizes a `<robot>` XML root with `.urdf` as a fallback hint.

## Scene data

Each link becomes a scene node. The robot's unique root link becomes the scene root,
and each other link sits below its parent link at the incoming joint's zero-position
transform. Geometry sits on separate child nodes at its authored origin. The scene uses
`SceneSpace::BLENDER`, with a right-handed basis, `+Z` up, and meters. Joint and geometry
origins use `xyz` translation and roll, pitch, and yaw in radians, composed as
`Rz(yaw) * Ry(pitch) * Rx(roll)`.

Set `UrdfOptions` through `ImportOptions::with_option`. `geometry_mode` defaults to
`VisualOnly`. `CollisionOnly` selects collision geometry, while `VisualAndCollision`
keeps both kinds in authored order within each link. Geometry nodes carry a string
`urdf.geometry.kind` with the value `visual` or `collision`. The importer reads boxes,
spheres, cylinders, capsules, and meshes. `primitive_segments` controls round
tessellation and defaults to 32.

Visuals can reference a named top-level material or define an inline material. An
authored `rgba` becomes the material's linear base color. A texture provides a base
color binding under the host's image load policy.

## Kinematic metadata

The importer preserves fixed, revolute, continuous, prismatic, floating, and planar
joints on their child link. The following keys are direct entries in node metadata.

| Key | Value |
| --- | --- |
| `urdf.joint.name`, `urdf.joint.type`, `urdf.joint.parent`, `urdf.joint.child` | Joint name, type, and link names as strings |
| `urdf.joint.origin.xyz`, `urdf.joint.origin.rpy` | Three-component vectors in meters and radians |
| `urdf.joint.axis` | Authored axis vector, with `+X` as the default for revolute, continuous, prismatic, and planar joints |
| `urdf.joint.limit.lower`, `urdf.joint.limit.upper`, `urdf.joint.limit.effort`, `urdf.joint.limit.velocity` | Authored scalar limits when present |
| `urdf.link.inertial.origin.xyz`, `urdf.link.inertial.origin.rpy` | Inertial frame in link-local meters and radians |
| `urdf.link.inertial.mass` | Mass in kilograms |
| `urdf.link.inertial.inertia.ixx`, `ixy`, `ixz`, `iyy`, `iyz`, `izz` | Inertia tensor components in kg·m² under the same key prefix |

## External assets and import modes

Mesh and texture references use the caller's `AssetIo`. For `package://<package>/<asset>`
references, set `package_roots` to map each package name to a directory reference in
the backend. Relative directory references resolve from the URDF file. Package suffixes
use plain slash-separated paths and must stay within the mapped directory when normalized.
The backend applies its own reference and file access policies to the expanded paths.

Meshes load through the format registry and retain the authored mesh scale. For example,
an STL mesh requires a registered STL importer. Lenient mode emits `urdf.mesh_format`
when a mesh cannot be recognized or located and keeps its placement node. Strict mode
fails the import in those cases. An undefined named material emits `urdf.material` in
Lenient mode and fails in Strict mode. Both modes reject malformed link and joint
hierarchies, including duplicate names, multiple roots, missing endpoints, and cycles.
The importer checks hierarchy depth, resource budgets, and cancellation as it parses
and builds the scene.

[Standalone URDF tests](../../crates/baozi-format-robotics/tests/urdf.rs)
