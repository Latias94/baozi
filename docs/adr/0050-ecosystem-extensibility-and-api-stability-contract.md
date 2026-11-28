---
status: accepted
date: 2026-11-28
authors:
  - Codex
decision_type: architecture
depends_on:
  - docs/adr/0006-public-api-versioning-and-crate-stability-policy.md
  - docs/adr/0049-fearless-architecture-reset-and-ecosystem-foundation.md
---

# ADR 0050: Ecosystem Extensibility and API Stability Contract

ADR 0049 establishes an owned, editable scene and a plugin architecture. This decision defines
how consumers construct and extend the scene and implement operation plugins in Rust.

## Release Baseline

The first canonical release establishes `0.1.0` as the baseline for these contracts. Before
publication, evolve draft contracts in place and update their callers, documentation, and tests
together. The release-unit crates share one workspace version and advance in lockstep through
`0.x`.

For published `0.x` versions, preserve source compatibility in patch releases. Ship intentional
user-visible breaks in a lockstep minor release and document them in the changelog. Plugin APIs
follow their assigned stability tiers. Stronger compatibility promises require explicit
promotion under the release policy. [ADR 0006](0006-public-api-versioning-and-crate-stability-policy.md)

## Core Types

Domain enums such as `TextureRole`, `TopologyKind`, `AuthoredTransform`, and `MetadataValue`
use `#[non_exhaustive]`. A caller should handle an unfamiliar case at its format or operation
boundary. Exporters apply their loss policies where the target cannot represent a value.
`Axis`, `Handedness`, `FrontFaceWinding`, `UvOrigin`, `TextureChannel`, and
`TextureChannelSwizzle` describe closed domains and support exhaustive matching.

`Node`, `LogicalMesh`, `Primitive`, `MeshInstance`, `Skin`, `Image`, `Sampler`, `Texture`,
`TextureBinding`, `Camera`, `Light`, `AnimationClip`, `AnimationChannel`, `MaterialVariant`, and
`ToonFactors` reserve space for future source-level fields through `#[non_exhaustive]`.
Callers construct them through `new` or `Default` and edit their public fields as needed.

`Scene` and `Material` intentionally support literals with `..Default::default()`. They are the
main assembly records for importers and consumers. Their public fields and those of fixed scalar
and vertex storage records form part of the `0.1.0` source API. Adding a field can break downstream
literals and patterns that enumerate every field. Extend a nested extensible entity or use metadata
for semantics owned by a format when either preserves the existing contract.

`Vec2`, `Vec3`, `Vec4`, `Quat`, `Mat4`, and `Aabb` retain their C layouts. `LocalAxes` and
`SceneSpace` are exhaustive Rust value types. `Mat4` stores columns and the normal cofactor
helper returns columns in the same order. `TextureTransform::to_affine2d` returns a row-major
Jacobian and translation for evaluating UVs.

Typed arena IDs remain scene-local indices. `Scene` builders maintain the links for newly
inserted nodes and mesh instances. Callers can also edit the arenas directly and validate the
scene at an operation boundary. `Scene::placements` expands authored instances, including their
additional local transforms. Exporters can include unreferenced meshes through
`Scene::placements_with_unplaced`. An explicit empty transform list represents zero placements.

## Cooperative Cancellation

`baozi-core` owns the shared `CancellationToken`. The facade and operation crates re-export the
same type. Each clone observes the same flag. Import, processing, and export translate a request
into their own operation error at a cancellation checkpoint. Cancellation follows each
operation's mutation or publication contract.

## Plugin Contracts

Format-owned option types opt in through `ImportOption` or `ExportOption`. Registry defaults
and per-call options use typed values. A plugin can read its own options without relying on
another format's configuration or the facade's built-in registry.

Importer utilities expose shared budgeting, streaming reads, and dependency discovery through
the operation context. The IO backend retains path authorization. Exporter utilities expose mesh
placement, loss reporting, and owned sidecar staging through the same contracts used by built-in
writers. Post-processing utilities expose domain-aware remapping and scene reference protection.
Each operation context owns its diagnostics and lifecycle.

## Integration Evidence

The facade integration test implements a custom importer, postprocess pass, and exporter outside
their defining crates and exercises the shared workflow. The onboarding guide describes how a
format plugin shares budgets, discovers dependencies, and participates in the host lifecycle.
[Ecosystem integration test](../../crates/baozi/tests/ecosystem_dx.rs) · [Format onboarding](../contributing/format-onboarding.md)
