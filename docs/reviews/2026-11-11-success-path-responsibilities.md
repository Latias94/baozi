# Decide the responsibilities of ordinary Scene execution

The next implementation replaces ordinary import's general Store publication lifecycle with one
direct session and replaces repeated semantic preparation with checked writes plus final relation
validation. The user delegated this decision, including breaking changes and deletion, on
2026-11-11. This report records a source-backed architecture decision, not a new performance result.
The [execution plan](../plans/2026-11-11-1800-refactor-ordinary-scene-session-plan.md) defines the
first complete slice and its subsequent migrations.

## What the comparison actually establishes

The accepted measured Baozi source remains `f3bc310`; the reviewed source starts at `abaff4d`
and advances only through documentation commit `c5b7a24` during review. Relevant runtime source
is unchanged. The local Assimp reference is 6.0.6 at
`a79ff6bbce54d3e01186a918dc6374ed55317426`. The final measured checkpoint still has the same
41 timing breaches in both complete rounds, with all five prescribed Darwin RSS comparisons
passing. The [qualified lane export](2026-11-11-domain-local-key-complete-lanes.csv) is unchanged.

One-facet STL memory import is 220.750 / 238.500 us for Baozi and 17.063 / 16.959 us for Assimp.
One-face OBJ memory import is 283.875 / 282.146 us for Baozi and 930.750 / 886.813 us for Assimp.
One-face OBJ normal preparation reverses that relationship: 138.021 / 137.167 us versus
5.771 / 5.833 us. This variation across paths does not support a Rust-versus-C++ conclusion.
The earlier large OBJ improvements also occurred within Rust, without introducing concurrency.

Current [stage attribution](2026-11-11-post-key-import-attribution.md) identifies fixed management
and data-dependent format/construction work. The [first-touch intervention](2026-11-11-executable-first-touch.md)
identifies code-page first use as a contributor. Neither identifies the complete remaining gap as
one removable routine. Inclusive timings, source lines and instruction sizes do not forecast the
latency of the proposed replacement. Prewarming is not a retained optimization.

## Multithreading and async are not the missing Assimp advantage

The maintained collector runs one fresh child at a time and waits for completion
(`scripts/run_asset_profile.py:233`, `:593`). Both workers call their synchronous import directly
within the admitted endpoint (`tools/consumers/assets/src/comparison.rs:188`;
`tools/consumers/assimp/src/main.cpp:647`). Memory input is already loaded before either pipeline
clock; successful memory lanes admit no external sidecar access.

Assimp's selected importer calls `InternReadFile` directly
(`repo-ref/assimp/code/Common/BaseImporter.cpp:110`). STL facets, OBJ records, PLY elements and
glTF meshes/primitives use sequential loops in their respective importers. Its ordinary
preprocessor and the comparator's smooth-normal preparation also execute sequentially
(`repo-ref/assimp/code/Common/ScenePreprocessor.cpp:50`;
`repo-ref/assimp/code/PostProcessing/GenVertexNormalsProcess.cpp:80`). The batch helper explicitly
has no threaded implementation (`repo-ref/assimp/code/Common/BaseImporter.cpp:629`). This finding
covers the inspected 6.0.6 paths and build, not every possible Assimp extension.

Baozi can already share an immutable plan across independent importing threads; the reentrancy
contract exercises separate sessions (`crates/baozi-import/tests/reentrancy_contract.rs:235`).
That supports aggregate throughput. Async can expose waits to an application or keep its calling
thread responsive. Neither changes the serial CPU work of one resident tiny input. Large STL
facet ranges and independent glTF accessors are possible parallel kernels after serial work is
reduced; no crossover or speedup is established in this review. The plan adds no scheduler/runtime.

## Remove the general publication product from ordinary import

Import has a fixed vocabulary, yet its bootstrap mints runtime keys, constructs dynamic policies/
catalogs, and produces ledger/start plans (`crates/baozi-import/src/store.rs:1235`). Binding,
attachment and admitted session backing follow before parsing
(`crates/baozi-import/src/session.rs:177`; `src/store.rs:857`). Startup also prepares a separately
retained fallback/evidence product (`crates/baozi-operation/src/retained/operation.rs:1717`).

Construction and publication supply the same policy separately; the candidate carries a detached
origin that is then paired with another assembly. The numerical protocol proves absence of
canonical batch tables and accepts absent evidence fields
(`crates/baozi-operation/src/retained/typed_output.rs:22`). These facts belong to the general Store
protocol. They do not validate imported geometry or make a truthful model result intrinsically
require a general retained-output product.

Keep one mutable session, the actual budget, physical leases, the pending candidate and final
control/account/generation commit. Make completion consume that bound owner. Remove independent
candidate/assembly/closure pairing, empty evidence seals and published numerical fallback/evidence.
Move immutable counters and the original error/storage into the result. First reuse the existing
ledger representation and arithmetic; subsequently replace its dynamic import labels with the
existing fixed enums. Do not introduce shadow counters, another budget implementation, or a
legacy-route retry.

Immutable association can be established once. Changing cancellation, remaining budget,
outstanding actions and physical-account poison still require checks at their real boundaries.
Moving terminal numbers never demonstrates that a physical allocation was freed. Numerical
attribution transfer and actual last-owner release remain separate.

## Replace semantic preflight and repeated destination proof together

Core currently validates seven domains, constructs storage/central plans, materializes tables,
then allocates central scratch and validates the actual tables
(`crates/baozi-core/src/canonical_scene/store/construction/node_scene/materialization.rs:287`,
`:326`, `:344`, `:358`). It carries prepared primitive/attribute descriptors and domain plan
arrays while final owners are built. Import also expands absent deformation and default profile
descriptors before submission.

Concrete repeated obligations include source and central camera/light placement counts, animation
scalar/time-order checks, metadata byte visits, closed material-local predicates, private
writer-generated pool coverage and count-catalog agreement. Keep each real input predicate once,
at the actual writer, and keep actual deferred cross-table joins once at final validation. Delete
the intermediate batches and duplicated checks with their work charges; do not add a cached proof
or a trusted-format branch.

Do not overstate current duplication: dense geometry already checks finite values at writing,
and central geometry does not repeat primitive vertex-index bounds. Their remaining improvement
is fusing source index qualification with its actual copy. Node graph normalization and mapping
are real required algorithms. Source values lost by projection, original source IDs and invalid
IDs that could collide with generated defaults cannot be checked solely in final destination data.

The replacement keeps typed invalid-input detail through local writing and final relations.
Validate remains a real phase after complete tables exist; entry or in-phase cancellation retains
DraftBuilt, commits zero Scenes and releases validation scratch. Final relation checks include
attachments, material/texture references, skin-instance compatibility, animation target/width
constraints and provenance/metadata ownership. Internal layout self-checks move to writer tests
or debug assertions where appropriate, not another production validation framework.

## Scope and verification

The independent resource review identifies another separable product: a canonical successful-input
manifest with graph quotienting, canonical transcripts/hashes, and negative namespace replay proofs.
These are mandatory ordinary-success work today (`crates/baozi-import/src/resource_graph/mod.rs:879`,
`:1042`), but inspected format/consumer code needs resource bytes, identities and declaring origins,
not a canonical graph digest. Primary identity is currently SessionOpaque, so inspected ordinary
success cannot become whole-manifest Replayable. A graph's complete-content digests remain useful
source facts; they do not require a graph digest or cross-session absence promise.

Replace that API explicitly with bounded observational resources and original dependency requests.
Preserve primary/acquired rows, complete-snapshot length/hash, honest identity stability, origin/
role/reference/target-or-unavailable joins and each admitted request. Keep authorization before
cache access, cached first failure, optional-loss policy, physical owners and private depth/cycle
limits. Distinct acquisitions must not merge merely because labels or contents match; report-local
IDs must not become Scene IDs or source ordinals. Delete quotient/transcript/negative-proof types,
their encoders and proof-only namespace fingerprinting when their real consumers disappear.
ADR 0041 changes with the explicit API break; no optional hidden canonicalizer is retained.

The first slice changes ordinary import and its Core integration seam; all four built-ins and
the independent format use it. Edit/postprocess and other real Store consumers migrate afterward;
their existence is the only reason to retain their old code temporarily. Remove protocol-only
tests as their APIs disappear, preserving unique malformed-input, budget, cancellation, generation,
wrong-session, error-owner and physical-release behavior.

This review ran no Cargo command, tests, profiler or performance campaign and changed no runtime
source. The recovered four documentation changes were reviewed and committed as `c5b7a24`; their
original runtime qualification identities were preserved. Subsequent implementation must use
ordinary end-to-end comparisons and the parent goal's unchanged absolute criteria.

Detailed independent source reviews are machine-local under
`.git/baozi-review/format-depth-execution/success-path-{operation,validation,concurrency,resource}-review.md`.
They retain individual file/line witnesses and limitations. This tracked report and its plan carry
the transferable decision; a normal clone does not include those machine-local reports.

A separate bounded plan review found zero concrete issues in the first direct-session delivery,
the construction migration and the final resource-record decision. Its final plan SHA-256 is
`f4f5e7f8f0da1115308f6cb40c090caad61e195f0211a3e3371023edd7d0cb76`, recorded at
2026-11-11T18:08:16+08:00 in the adjacent machine-local `success-path-plan-review.md`.
All five review agents are closed. This is design review, not implementation qualification.
