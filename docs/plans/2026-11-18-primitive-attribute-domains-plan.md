---
title: "Remove the unsupported instance attribute domain before v1"
type: refactor
date: 2026-11-18
execution: code
parent_plan: docs/plans/2026-11-10-1234-refactor-format-depth-extension-plan.md
baseline: 5fbdb5d1
assimp_reference: a79ff6bbce54d3e01186a918dc6374ed55317426
---

# Describe the three implemented primitive attribute domains

Delete `AttributeDomain::Instance` and its unreachable readers, validators,
failure cases and documentation promises. No supported format produces it,
no retained instance attribute owner exists, and checked geometry construction
rejects every declaration in that domain. An unreleased v1 does not need a
compatibility alias for a request that can never produce usable output.

Assimp 6.0.6's actual node/mesh production supplies the reference: a node owns
its transform and mesh references, and geometric fields belong to the mesh.
Baozi's implemented Vertex/Corner/Face domains remain primitive-owned.
Keep real mesh placements, generation-qualified MeshInstance IDs, independent
skin palettes, morph overrides, instance animation targets and metadata with
their dedicated owners. Do not copy Assimp's mesh-owned skin restriction into
Baozi or add a generic instance-field subsystem.

## Bounded implementation

1. Remove the enum member and make primitive cardinality, tuple source
   selection and snapshot domain encoding total for Vertex/Corner/Face.
2. Remove only now-impossible Instance checks and tautological domain checks.
   Keep Position/Tangent/UV/SmoothingGroup rules and real scalar/lane limits.
3. Prune obsolete Instance misuse cases from existing tests while retaining
   their supported-domain rejection, sparse precision and generation coverage.
4. Migrate the actual excluded Assets and fuzz consumers. Correct the nine
   active contracts/guides, including the already-unsupported Face UV claim.

Use existing Core/Postprocess/format/consumer regressions for shared mesh
placement, skin palettes, morph defaults/overrides, instance-target animation,
F64 sparse fields, Face UV rejection and detached application output. The
main thread alone runs toolchain commands serially with the existing target.
Compile and execute the affected packages/consumers, run appropriate strict
lint and formatting, and check the final source census. No new test framework
or duplicate compatibility route is required.

This is an API/model cleanup with no latency claim. The last complete
110-path/RSS qualification belongs to `5fbdb5d1`; ordinary samples are not
repeated for an unreachable enum case. Requalify final integrated source at
the next actual performance/final acceptance boundary. The original goal
remains active.

## Execution status

The complete source/Assimp investigation and implementation are finished.
Seventeen Rust files remove the unsupported enum case and its impossible
branches; nine active documents describe the actual model. The touched scalar
contract also removes hypothetical public format/packed-codec promises without
introducing runtime machinery.

Workspace all-target/all-feature check passes. Core/Postprocess nextest passes
1,113 with six existing skips, and the three real glTF instance suites pass
41. Strict affected Clippy, eleven affected doctests, Assets 145/one existing
skip, Scene ten, fuzz sixteen/all binaries, formatting and diff checks pass.
Existing tests preserve valid domain tags, precision, tuple cardinality,
Face UV rejection, placement IDs, independent skin palettes, morph overrides,
instance animation targets and detached application buffers.

The [implementation report](../reviews/2026-11-18-primitive-attribute-domains.md)
records the evidence boundary. No new ordinary110/RSS campaign or latency
gain is claimed for this unreachable-case cleanup; the last complete numeric
result belongs to `5fbdb5d1`. The parent goal remains active.
