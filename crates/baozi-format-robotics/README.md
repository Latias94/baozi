# baozi-format-robotics

Import URDF robots and MuJoCo MJCF models into Baozi's typed scene. Both importers use meters,
`+Z` up, and a right-handed scene basis. Link and body transforms, visual geometry, supported
materials, and authored joint metadata are available to renderers and scene tools.

The `urdf` and `mjcf` Cargo features are independent and enabled by default. Register
`UrdfImporter` or `MjcfImporter` through `baozi_import::Importer`, or use the built-in registry
with `baozi/format-urdf` and `baozi/format-mjcf`. Other Baozi plugins in that registry resolve
nested mesh formats through the application's `AssetIo` policy.

[URDF profile](../../docs/formats/urdf.md) · [MJCF profile](../../docs/formats/mjcf.md)
