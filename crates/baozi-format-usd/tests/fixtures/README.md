# OpenUSD integration fixtures

`moving_mesh.usda` and `animated_skin.usda` are Baozi test scenes. The text layers encode a
moving quad and a two-joint skin whose mesh uses a nonidentity geometry bind transform.
Their Crate and package equivalents were generated with Apple USD Tools 0.25.11.

```sh
USD_WRITE_NEW_USDC_FILES_AS_VERSION=0.8.0 usdcat moving_mesh.usda -o moving_mesh.usdc
USD_WRITE_NEW_USDC_FILES_AS_VERSION=0.8.0 usdcat animated_skin.usda -o animated_skin.usdc
usdzip moving_mesh.usdz moving_mesh.usdc
usdzip animated_skin.usdz animated_skin.usdc
usdchecker moving_mesh.usdz
usdchecker animated_skin.usdz
```

Verify the integration fixtures and private Crate decoder fixtures from the crate directory
with `shasum -a 256 -c --quiet SHA256SUMS`. The separate Pixar asset supplies an independent
deformation oracle. [Pixar comparison](../../../../docs/testing/usd-oracle.md)
