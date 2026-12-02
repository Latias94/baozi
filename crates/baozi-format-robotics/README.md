# baozi-format-robotics

Import URDF robots and MuJoCo MJCF models into Baozi's typed scene. Both importers use meters,
`+Z` up, and a right-handed scene basis. Link and body transforms, visual geometry, supported
materials, and authored joint metadata are available to renderers and scene tools.

MJCF frames compose their rigid poses into their children while preserving the body
hierarchy. Sites import as pose markers without render geometry. In both formats,
nested mesh scenes retain each placement's inherited visibility even when visible
and hidden placements share the same mesh.

The `urdf` and `mjcf` Cargo features are independent and enabled by default. Register
`UrdfImporter` or `MjcfImporter` through `baozi_import::Importer`, or use the built-in registry
with `baozi/format-urdf` and `baozi/format-mjcf`. Other Baozi plugins in that registry resolve
nested mesh formats through the application's `AssetIo` policy.

[URDF profile](../../docs/formats/urdf.md) · [MJCF profile](../../docs/formats/mjcf.md)
