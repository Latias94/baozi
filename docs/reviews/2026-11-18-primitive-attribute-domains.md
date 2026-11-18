# Remove the unsupported instance attribute domain

The public attribute-domain enum now describes the three implemented
primitive owners: Vertex, Corner and Face. `AttributeDomain::Instance` had
no supported producer, retained owner or successful reader. Every geometry
writer rejected it, yet the public vocabulary and active documentation
promised instance attributes. Remove that incomplete contract before v1
instead of adding compatibility aliases or another storage subsystem.

## Assimp and the actual ownership boundary

At Assimp 6.0.6, `a79ff6bbce54d3e01186a918dc6374ed55317426`, `aiNode`
holds a transform and mesh indices while `aiMesh` owns geometric arrays.
The actual glTF importer creates those mesh arrays, then assigns existing
mesh indices to nodes. FindInstances compares mesh-level data and rewrites
node references; it does not create a generic instance-attribute domain.
This supplies a mature responsibility boundary for the cleanup.

Baozi's real `MeshInstanceId` and node-to-mesh placement rows remain. Dedicated
instance skin selection, morph overrides, instance animation targets,
metadata, source identity and base-pose/application evaluation remain with
their existing owners. Those are supported capabilities, independent of
primitive attribute cardinality. In particular, Assimp's mesh-owned skin
storage is not a reason to discard Baozi's independent instance palettes.

## Deleted implementation and promises

Seventeen Rust files remove the enum member, cardinality/schema rejection
arms, unreachable sampling/panic paths and obsolete negative test rows.
Private tuple source selection and snapshot domain encoding become total
functions over the three valid cases. Normal/Color schema checks no longer
test an exhaustive domain list. Snapshot tags for Vertex/Corner/Face remain
unchanged. Position/Tangent/UV/SmoothingGroup rules, scalar/lane constraints,
sparse values, real Face UV rejection and generation lookup remain.

The actual Assets and fuzz consumers migrate with the library. Nine active
contracts/guides remove unsupported instance-attribute fields, ownership
edges, examples, cardinality and conversion promises. The public model now
separates primitive fields from implemented mesh placement/deformation data.
The consumer guide also drops its unsupported Face-UV claim; the existing
schema continues to admit Vertex/Corner UVs. A touched tangent paragraph
follows the existing base-frame contract: Position morph deltas remain,
while Normal/Tangent morph dependencies retain their documented restriction.
ADR 0030 also drops hypothetical `AttributeFormat`/`ComponentType` and
registered packed-payload claims that have no public implementation. Actual
authoring and readers use F32/F64/U32/I32; adapters decode source widths and
normalization. Real named tangent-meaning declarations remain separate.

This is a breaking v1 API cleanup. Callers should remove requests/matches
for the deleted enum value; no valid authored Scene ever contained it.
Other domain requests must not be silently retargeted. No new rejection,
compatibility backend, schema version or format is introduced.

## Verification boundary

Rust 1.95 workspace all-target/all-feature check passes. Core/Postprocess
nextest passes 1,113 tests with six existing skips across 22 binaries,
run `ae70bf54-cade-46f6-ad58-491a245ac0ad`. The three glTF influence/morph/
morph-animation suites pass all 41 tests, run
`63d264c1-1168-4b50-b1cf-ff3859335c94`. Strict all-target/all-feature
Core/Postprocess Clippy and all eleven affected doctests pass.

Assets passes 145 with one existing skip, Scene passes ten including its
independent format, fuzz passes sixteen and all fuzz binaries compile.
Formatting and diff checks pass. Existing shared-placement, independent-skin,
morph-default/override, instance-animation, sparse-F64, tuple and Face-UV
regressions remain the acceptance tests; no new synthetic feature or test
framework replaces them. No Rust `AttributeDomain::Instance` reference
remains in the actual crates, consumers, fuzz, candidates or scripts. The
nine touched active contracts/guides have no instance-attribute promise.

No latency gain is claimed from removing an unreachable enum case. The
last complete [110-path/RSS campaign](2026-11-18-opened-shared-primary.md)
belongs to `5fbdb5d1`; it has nine timing breaches per round and does not
qualify this subsequently edited source. The original goal stays active.
Machine-local `primitive-attribute-domains-20261118-*` retains exact commands,
passing results and source association. This bounded cleanup has no new
whole-workspace runtime, actual-archive, ordinary110 or RSS qualification.
The initial all-target workspace compilation and the named executed scopes
above are its current evidence, independently of the earlier full campaign.
