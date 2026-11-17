# Limit actual glTF mesh names

Remove the preflight restriction on hypothetical per-primitive names. A selected
source mesh already becomes one logical mesh with its original name and ordered
primitives. The importer never writes the `mesh-name#primitive` strings whose
lengths this old loop checked.

This is a format-specific correction to the current representation, not a new
shared interface or a repair of the three original first-use timing differences.
Baseline is `a127005b`. All Baozi-owned contracts remain the unpublished v1.

## Actual rejection and ownership

`preflight_canonical_base_strings` checks the real mesh name against
`max_string_bytes` and adds its bytes once to `max_canonical_string_bytes`.
It then walked every primitive and computed a longer synthetic name for each
nonzero ordinal. Only that second loop and its private `primitive_name_len` and
`decimal_digits` helpers are removed.

`build_geometry_storage` still owns the original name once in `LogicalMeshStorage`.
Submission passes it to `GeometryLogicalMeshAuthoring::with_name`; primitive
descriptors have no entity-name field. Real text admission, canonical accounting,
source origins, primitive order, geometry, cancellation and dependency ordering
retain their actual owners. Both real name limits still reject before dependency
acquisition. The unrelated PLY decimal helper remains.

Local Assimp 6.0.6 creates one `aiMesh` per source primitive and gives split meshes
suffixes. Baozi's logical mesh/primitive model does not require that representation
or its names. No fallback, compatibility entry or alternate validation mode is
introduced.

## Regression that distinguishes the rule

The replacement public import test uses an embedded GLB, unnamed nodes, no
appearance strings or URI baggage, one source mesh, eleven primitives and valid
three-vertex triangles. Its two names are `"n"` and `"nnn"` under a three-byte
per-string cap. Both actual names fit; the old hypothetical suffix fails.
Successful import asserts the exact original name, one logical mesh, all eleven
primitives and every primitive's vertex/corner/face counts.

Before the production deletion, the new success regression fails with
`max_string_bytes`, while the new real overlong-name negative passes. After the
deletion both pass. The separate existing canonical-name-limit rejection remains:
the 4,096-byte logical name exceeds its 4,095-byte aggregate cap before a sidecar
can be requested. A new four-byte actual-name negative independently preserves the
per-string denial before dependency I/O and source-scope publication.

The removed suffix-named test did not isolate its claimed rule. Its original
fixture retained `"Root"`, `"TriangleNode"`, appearance names and longer URIs
while setting the cap to three. With the synthetic check absent, a later real
name could produce the same asserted resource category. Replace that misleading
coverage instead of preserving it as an unpublished compatibility requirement.

The independent bounded reader confirms the name-writing inventory, actual limit
ownership and that test confound. It reviews the fixed baseline source; parent
execution and patch review supply the actual correction evidence.

## Verification and performance scope

The first two-test run records one expected failure and one passing real-limit
control. The corrected focused run passes all three selected cases, including
the retained canonical-name denial. All **544 glTF all-feature tests pass**.
Strict glTF all-target/all-feature Clippy with `-D warnings`, workspace fmt and
diff checks pass. The actual Assets consumer passes **145 tests**, with its one
existing skip, using the shared root target and normal test threads. The frozen
1,071 verification inputs remain unchanged through that consumer run; only the
three owned glTF source/test inputs differ from the preceding qualified source.

The scope is this format correction and its public consumer. Unaffected
workspace suites, packages, sanitizers and platform checks are not rerun.

No ordinary latency comparison, native capture or memory campaign is performed
for this deletion. It removes actual rejected-input behavior and an unused
per-primitive loop; no elapsed speedup is claimed. The complete 110-path/RSS/
archive qualification still belongs to the preceding
[polygon implementation](2026-11-18-single-polygon-postflight.md).
Its same three original timing failures and the parent goal remain open.

The separate [Scene-root transport audit](2026-11-18-scene-root-transport.md)
selects no heap-root rewrite from instruction shares or aggregate type size.
Machine-local `gltf-actual-mesh-name-20261118-*` retains the actual red/green
commands and logs. Both bounded source readers are closed. No push, PR or package
publication occurs.
