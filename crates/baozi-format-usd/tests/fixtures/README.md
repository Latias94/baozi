# OpenUSD integration fixtures

`moving_mesh.usda` and `animated_skin.usda` are Baozi test scenes. The text layers encode a
moving quad and a two-joint skin whose mesh uses a nonidentity geometry bind transform.
Their Crate and package equivalents were generated with Apple USD Tools 0.25.11.
`inherited_material.usda` encodes inherited, local, and stronger ancestor bindings, including
a relationship with delete and prepend operations. OpenUSD 25.11 `ComputeBoundMaterial`
returned the same material for each mesh in both encodings.
`skinned_morph.usda` supplies the combined skinning and blend shape oracle.
`custom_properties.usda` and `materialx_standard.usda` exercise authored DCC properties and
a MaterialX Standard Surface network. Their paired Crate layers use OpenUSD 25.11.
`point_instancer.usda` targets a mesh beneath a pure `over`. Its Crate counterpart uses
OpenUSD 25.11 `Sdf.Layer.CreateAnonymous`, `ImportFromString`, and `Export` with the same
version override, preserving the case where the Crate omits the default `over` specifier.
`point_instancer_masks.usda` covers empty IDs and authored signed 64-bit `inactiveIds` opinions.
`relationship_list_ops.usda` and its Crate counterpart supply the stronger layer of a
prototype relationship with independent delete, prepend, and append edits.
`inherited_visibility.usda` covers hidden attachments, including a mesh detached by a
transform reset. Pixar OpenUSD 25.11 `ComputeVisibility()` reports the hidden scope and
all its descendants as `invisible` and the sibling mesh as `inherited`.
`visual_defaults.usda` compares the supported camera and light schemas with omitted and
explicit defaults. OpenUSD 25.11 returns equal attribute values for every prim pair,
including `DistantLight` intensity `50000` and angle `0.53` degrees.

```sh
USD_WRITE_NEW_USDC_FILES_AS_VERSION=0.8.0 usdcat moving_mesh.usda -o moving_mesh.usdc
USD_WRITE_NEW_USDC_FILES_AS_VERSION=0.8.0 usdcat animated_skin.usda -o animated_skin.usdc
USD_WRITE_NEW_USDC_FILES_AS_VERSION=0.8.0 usdcat inherited_material.usda -o inherited_material.usdc
USD_WRITE_NEW_USDC_FILES_AS_VERSION=0.8.0 usdcat custom_properties.usda -o custom_properties.usdc
USD_WRITE_NEW_USDC_FILES_AS_VERSION=0.8.0 usdcat materialx_standard.usda -o materialx_standard.usdc
USD_WRITE_NEW_USDC_FILES_AS_VERSION=0.8.0 usdcat point_instancer_masks.usda -o point_instancer_masks.usdc
USD_WRITE_NEW_USDC_FILES_AS_VERSION=0.8.0 usdcat relationship_list_ops.usda -o relationship_list_ops.usdc
USD_WRITE_NEW_USDC_FILES_AS_VERSION=0.8.0 usdcat inherited_visibility.usda -o inherited_visibility.usdc
USD_WRITE_NEW_USDC_FILES_AS_VERSION=0.8.0 usdcat visual_defaults.usda -o visual_defaults.usdc
usdzip moving_mesh.usdz moving_mesh.usdc
usdzip animated_skin.usdz animated_skin.usdc
usdzip point_instancer.usdz point_instancer.usdc
usdchecker moving_mesh.usdz
usdchecker animated_skin.usdz
```

Verify the integration fixtures and private Crate decoder fixtures from the crate directory
with `shasum -a 256 -c --quiet SHA256SUMS`. The separate Pixar asset supplies an independent
deformation oracle. [Pixar comparison](../../../../docs/testing/usd-oracle.md)
