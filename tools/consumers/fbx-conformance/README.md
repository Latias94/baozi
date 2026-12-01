# FBX conformance consumer

Default tests compare Baozi's Strict FBX import with pinned ufbx world-space polygons for static,
compressed, mirrored/pivoted, rigid animated, and skinned animated inputs. They check each
polygon's winding, connectivity, and corner positions at authored rest and at fractions `0`,
`0.37`, and `0.73` of both clips. Separate tests retain the Strict GLB readback checks. The test
run does not need ufbx or a C compiler.

```sh
cargo +1.95.0 nextest run --locked -p baozi-fbx-conformance-consumer
```

[Fixture provenance, comparison, and regeneration](../../../docs/testing/fbx-oracle.md)
