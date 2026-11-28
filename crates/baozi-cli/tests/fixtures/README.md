# Animated OpenUSD CLI fixtures

`animated_skin.usda` is Baozi-authored. It adds face-varying normals to the importer fixture
so the CLI can exercise pose comparison and baking on skinned mesh corners. The mesh also
has a geometry bind transform and a child joint animated across two samples.

Run these commands in this directory with Pixar OpenUSD v25.11 or Apple's equivalent USD tools.

```bash
USD_WRITE_NEW_USDC_FILES_AS_VERSION=0.8.0 usdcat animated_skin.usda -o animated_skin.usdc
usdzip animated_skin.usdz animated_skin.usda
usdchecker animated_skin.usdz
```
