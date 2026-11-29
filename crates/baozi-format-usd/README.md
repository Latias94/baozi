# baozi-format-usd

Import OpenUSD runtime assets into Baozi scenes. Register `UsdImporter` with a custom importer
or enable `baozi/format-usd` to use the built-in format registry.

The importer reads USDA, Crate 0.8 USDC, and aligned USDZ packages. It projects mesh
prototypes from static `PointInstancer` batches and reads selected USD Preview Surface and
MaterialX networks. Pass `CustomPropertiesOptions` through the import options to capture
authored custom attributes and primvars under `usd.custom`.
