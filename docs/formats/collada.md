# COLLADA 1.4 and 1.5

Enable `baozi/format-collada` or register `baozi_format_collada::ColladaImporter` directly.
It reads `.dae` documents with versions 1.4.0, 1.4.1, and 1.5.0. `inspect --scenes` reports the visual
scene catalog and its default. `inspect --deps` reports image references before decoding geometry.

```sh
baozi inspect robot.dae --scenes
baozi inspect robot.dae --deps --json
baozi convert robot.dae robot.glb --strict --loss-policy lenient
```

## Geometry and placement

Positions remain in `Positions::F64`. The importer preserves polygon boundaries, separate line
strips and triangle strips or fans, and indexed Corner-domain normals, colors, tangents,
bitangents, and texture coordinates. Texture channels retain their source set number in the name
even when the scene stores the channels in compact order. The document's up axis and units are
carried into `SceneSpace`.

The selected visual scene can reference other nodes in the same document. Each occurrence
retains its transform stack and can share a mesh. Matrices, translation, axis-angle rotation,
scale, look-at, and skew follow the authored order. `bind_material` resolves surface symbols
and maps texture coordinates for each mesh occurrence.

## Appearance and deformation

The `profile_COMMON` material path reads Lambert, Phong, Blinn, and Constant shaders and
their supported texture and transparency bindings. Images are loaded through root-confined
`AssetIo` references or read from supported embedded data. The importer retains perspective and
orthographic cameras and common light types. Converting to GLB can report losses for F64
coordinates, Legacy material factors, or light properties outside glTF's range.

Skinning retains inverse binds, bind-shape transforms, and vertex weights. Morph controllers
support `NORMALIZED` and `RELATIVE` position targets, including a morph beneath a skin.
Animation supports scoped SIDs, transform components and TRS-representable matrices, morph
weights, named clips, STEP and LINEAR, and Bézier tracks whose time control points land at
the segment thirds. A changing step segment mixed with continuous interpolation on the same
property, weighted Bézier timing, and animated matrix shear produce diagnostics in Lenient
mode and an error in Strict mode.

## Validation

The XML reader requires UTF-8, caps depth and attributes, and rejects DTDs and duplicate IDs.
Both modes enforce import limits, local node-cycle checks, and scene invariants. Lenient mode
can retain known exporter quirks such as whitespace inside a local ID, and skip unsupported
geometry such as faces with holes. See the pinned Assimp fixtures for geometry, lights, cameras,
and animated skin readback coverage. [Reference fixtures](../../tools/consumers/assets/fixtures/references/README.md)
