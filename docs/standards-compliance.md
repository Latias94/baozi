# Baozi 0.2.0 glTF conformance

When Strict import is selected, Baozi 0.2.0 defaults to `GltfStrictPreset::KhronosValidator`.
It uses the Khronos Validator's numeric rules for normal and tangent direction length, node
and animation quaternion length, node quaternion component bounds, and skin weight sums.
Use `GltfStrictPreset::Exact` or `--strict --gltf-strict-preset exact` for the 0.1.x checks.
Stored Strict session revisions with an omitted preset replay with `Exact`.
[Numeric tolerances and overrides](formats/gltf.md#strict-numeric-tolerances) ·
[Khronos glTF Validator 2.0.0-dev.3.10](https://github.com/KhronosGroup/glTF-Validator/releases/tag/2.0.0-dev.3.10)

The glTF and GLB writers normalize near-unit node TRS quaternions into the valid component
range when necessary and retain the precision of valid inputs. The facade regression exports
a quaternion with a component one F32 step above `1` and reads back the repaired rotation
under both Strict presets in glTF and GLB.
[Rotation readback under both Strict presets](../crates/baozi/tests/gltf_export.rs#L64) ·
[Quaternion component bounds and precision](../crates/baozi-export-gltf/tests/gltf_transforms.rs#L22)

The conformance suite compares geometry, scene selection, skinning and animation for pinned
Khronos samples with gltf-rs. The `SimpleSkin` regression exercises the Validator profile's
acceptance of rounded animation quaternions and the legacy `Exact` behavior. The corpus fidelity
job runs the pinned Khronos Validator on emitted assets. Evidence applies to the fixtures and
observables each check covers.
[glTF conformance consumer](../tools/consumers/gltf-conformance/README.md) ·
[CI gates](contributing/ci.md) · [Core and extension inventory](formats/standards-compliance.md)
