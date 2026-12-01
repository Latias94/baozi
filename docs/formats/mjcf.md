# MuJoCo XML Format (MJCF)

Enable `format-mjcf` in `baozi`, or enable `mjcf` and register `MjcfImporter` when using
`baozi-format-robotics` directly. The `<mujoco>` root identifies the format even without
an extension. A `.mjcf` extension also selects the importer when the header is inconclusive.
Files with the generic `.xml` extension require a matching root.

## Scene data

The importer emits a static scene in `SceneSpace::BLENDER`, with `+Z` up and lengths in
meters. Bodies retain their hierarchy and local poses. Geoms, lights, and cameras are
placed under the declaring body or at the scene root when declared directly in
`<worldbody>`.

The default orientation is the identity. `quat` is written in MuJoCo's WXYZ order.
`euler` follows `compiler/eulerseq` (`xyz` by default), with lowercase axes interpreted
as rotating axes and uppercase axes as fixed axes. `euler` and `axisangle` use
`compiler/angle` (`degree` by default). `xyaxes` and `zaxis` specify local basis vectors.
Defaults inherit from their enclosing class. The nearest body's `childclass` selects
defaults unless an element supplies its own `class`. A closer orientation attribute
replaces the inherited orientation even when it uses a different representation.

`MjcfOptions` controls geometry selection and tessellation. `VisualOnly` uses MuJoCo's
default visible groups 0, 1, and 2. `AllGeoms` selects every group and
`GroupFilter(vec![...])` selects an explicit list. Selected geom nodes retain integer
`mjcf.geom.group`, `mjcf.geom.contype`, and `mjcf.geom.conaffinity` metadata.
Box, sphere, cylinder, capsule, ellipsoid, and plane geoms are tessellated. Curved shapes
use 32 radial segments by default. Geom sizes use the authored half-lengths and radii.
Each zero plane half-size is bounded independently by `plane_extent`, which defaults to
10 meters. `fromto` places a capsule, cylinder, box, or ellipsoid at the segment midpoint
and aims its local `+Z` from the first endpoint to the second. For capsules the segment
connects the centers of the end caps.

Each body with joints carries an ordered `mjcf.joint.items` metadata array. Entries
record the joint `type`, optional `name`, body-local `pos` and `axis`, effective
`limited` flag, `damping`, and any authored `range`. Hinge and ball ranges are stored
in radians and slide ranges in meters. `<freejoint>` records the free type, optional
name, disabled limits, and zero damping. Joint data does not drive the scene pose.

The importer places perspective and orthographic cameras and active directional,
point, and spot lights in their authored local frames. Camera `fovy` uses degrees for
perspective and meters for orthographic projection. Spotlight cutoff uses degrees.
Camera clipping uses a 0.1-meter near plane, an infinite perspective far plane, and a
1000-meter orthographic far plane. Dynamic camera and light tracking, camera sensor
intrinsics, simulation, and animation are outside the import profile.

## External assets and limits

An `<include file="..."/>` inserts the children of a nonempty `<mujocoinclude>` document
at the include location. Each reference resolves through `AssetIo` from the file that
declared it. The importer checks active resolved paths for cycles, including lexical
aliases such as `./part.xml`, and allows at most `min(32, max_depth)` include hops from
the main file. Individual XML documents and the expanded tree also respect `max_depth`
and the shared robotics XML limit of 256 elements in depth. The primary model and its
sidecars share the file and byte quotas in `ImportLimits`. Decoded data and tessellation
are budgeted, and cancellation is checked during reads and scene assembly.

`compiler/strippath` removes both slash styles from mesh and texture file names before
`meshdir` or `texturedir` is applied. Absolute references bypass a directory prefix and
still go through the backend's path policy. Relative directories and remaining file
paths resolve from the XML file declaring the asset. Referenced meshes use the host's
registered mesh importers, for example STL and OBJ. Mesh vertex placement subtracts
`refpos`, applies the inverse `refquat`, then applies the authored `scale`.

Referenced materials preserve base color, opacity, metallic and roughness factors,
specularity, and legacy shininess. Authored reflectance is stored as
`mjcf.material.reflectance`. A geom's RGBA overrides the linked material color when it
differs from the built-in geom color. File-backed 2D and single-image cube textures
become base-color bindings. The source type is recorded as `mjcf.texture.type`; the
cube image is sampled as a 2D texture. Texture loading follows `ImageLoadPolicy`.

## Import modes

Malformed XML, include cycles, invalid orientations, duplicate or unknown default
classes, cancellation, and exceeded limits fail in either mode. Strict mode rejects
recoverable unsupported features that Lenient mode diagnoses and skips. For example,
`mjcf.mesh_format` covers proprietary MuJoCo `.msh`, unsupported inline meshes, and
unrecognized nested mesh formats. `mjcf.mesh_reference` reports missing mesh asset
declarations. Unsupported geom types, mesh-fitted primitives, image lights, and
unsupported referenced textures have diagnostics under `mjcf.*`. Procedural texture
generation, multi-face cube mapping, skyboxes, and MuJoCo physics are outside the
import profile.

## Verification

- [MJCF registry, include, defaults, assets, pose, and limit tests](../../crates/baozi-format-robotics/tests/mjcf.rs)
