# Qualify and map selected geometry in one pass

The selected-geometry transaction previously qualified every captured replacement,
then resolved the same targets again while planning output shape and attribute
mapping. Direction-changing replacements also revisited the primary descriptors
for precision/dependency decisions and Normal/Tangent index recording.

The [execution plan](../plans/2026-11-19-selected-source-single-pass-plan.md)
places those duties in the existing `GeometrySelectionPlan::try_new` loop.
The transaction supplies its actual geometry, deformation and generation, maps
the concrete errors and binds the result. The standalone all-selection qualifier
and its production traversal accessor are removed. No new source facade, cached
schema, compatibility route or numerical algorithm is introduced.

Pinned Assimp 6.0.6, `a79ff6bbce54d3e01186a918dc6374ed55317426`, makes local
prerequisite/output decisions in `GenVertexNormalsProcess::GenMeshVertexNormals`
and `CalcTangentsProcess::ProcessMesh`. That is the responsibility reference for
this cut. Baozi retains its own numerical policies, typed failures and reversible
Scene publication.

## Behavior and actual work

Each captured target resolves once, with generation, mesh/local bounds and checked
row arithmetic in the same admitted action. A direction-changing replacement
checks actual morph dependencies and fuses primary precision/Tangent dependency
decisions with the existing dependency-index recording. Its selected UV is looked
up once. These source duties still precede the same target's shape validation.
Destination attribute enumeration, immutable scalar writes, metadata closure,
detached evidence and final control remain real, separately owned work.

Private malformed batches now fail in canonical replacement order: an earlier
shape failure can precede a later dependency or invalid-target failure. This is
an intentional pre-release breaking change. Public explicit requests still resolve
all IDs in caller order before duplicate/topology checks. There is no global
terminal-priority change. Every rejected operation must retain the original Scene
and generation. Removed actions have no dummy charge; the unpublished work
contract remains `typed-scene-preparation-actions/v1`.

## Acceptance audit follow-up

A bounded current-source audit maps U1–U8, R1–R9 and AE1–AE4 to their actual
production owners, named tests and existing source-qualified executions. It finds
no absent format or extension capability. Two narrow discrepancies remain distinct:

- Initial authored-index errors already retain precise coordinates. Internal edit
  writers reject an inconsistent destination domain with a generic typed invariant.
  The audit establishes no reachable malformed public request, but the original
  U3.5 acceptance still promises precise edit detail. That item remains open for a
  bounded error-path correction; changing the plan wording is not its completion.
- One test completes an actual original transaction with a requested rejection
  and no finer cause, then checks the existing fallback's class, code, explicit
  unavailable-detail text and absent fabricated source. The original Scene and
  generation remain intact. No new failure-injection or validation framework is
  introduced.

The original read-only audit remains unchanged at
`.git/baozi-review/format-depth-execution/u1-u8-completion-audit-20261119.md`;
its receipt scopes describe the source before this candidate. The new fallback
test's execution is covered by the qualification below.

## Current-source verification

The all-feature workspace nextest run `8995ead0-fffe-404b-b01b-2511b81e2eb3`
passes 2,964 tests with six existing skips. It includes the new canonical-order
regression's seven actual completed actions and original Scene/backing checks,
the original public ID-order tests, and the unknown-detail fallback regression.
The new typed adapter initially fails compilation because its Build arm inferred
a bare runtime error; explicitly mapping that original error into
`SceneEditRejection::Runtime` fixes the mismatch without changing its cause.
Both the initial failure and successful retry receipts remain intact.

All 1,070 qualification inputs remain frozen through verification and timing.
Workspace formatting, all thirty doctests and strict all-target/all-feature
workspace Clippy pass. Assets all-feature nextest passes 146 tests with one
existing skip, run `2c85ae59-4051-4a47-9e55-1e12bb5af8a0`; strict all-target/
all-feature Assets Clippy also passes. The ordinary release build uses the same
compiler, allocator, flags and original consumer. Its SHA-256 is
`82a4a3d1bdc08fe624d27d249c63b4b89fe0818e0abe8d06fb96c327a24a9a02`.
All 602 ordinary build inputs match the frozen candidate. The build restores
only the established isolated source's 1,011 inputs; it does not restore the
production checkout.

The ordinary reference is runtime `11b1c976`, binary SHA-256
`2bed7b760d03d2d93606878c7401aa8ac66fcf1572a1a07571e122ce6184b024`;
all 602 runtime inputs match. The current original OBJ1 memory Prepare values
remain 28.166/28.292 us versus Assimp 4.979/4.708 us from the
[complete comparison](2026-11-19-direct-spatial-fields.md). Current native
instruction counts locate overhead outside normal generation; they predict no
elapsed saving for this particular deletion.

## Two reversed ordinary comparisons

Run the existing original32 memory subset in reference/candidate order, then
candidate/reference order. Each engine/path retains twenty successful fresh
children after three excluded children. All original model and precision oracles
pass. There are no agents, builds, tests or competing collectors during timing.
The [64-row export](2026-11-19-selected-source-single-pass-paired.csv) includes
both Baozi binaries, each one's same-round Assimp values and every endpoint IQR.

There are **zero repeated gains and zero repeated regressions**. A repeated
change requires its absolute median delta to exceed both endpoint IQRs with the
same sign in both rounds. Do not interpret the following nominal decreases as
established speedups.

Values are microseconds, round one / round two. Assimp is the candidate's
same-round pinned control:

| Memory path | Reference Baozi | Candidate Baozi | Candidate-round Assimp |
| --- | ---: | ---: | ---: |
| OBJ1 Prepare | 28.4375 / 27.2500 | 27.7290 / 25.8540 | 4.8540 / 4.5620 |
| OBJ16384 Prepare | 568.6250 / 574.8330 | 566.2085 / 569.6245 | 532.0415 / 528.5000 |
| STL1 Import | 57.7085 / 62.9790 | 58.9375 / 57.8750 | 14.6665 / 14.4790 |
| GLB32 Import | 270.6250 / 263.7290 | 273.2915 / 296.9790 | 168.3955 / 173.0210 |

OBJ1 Prepare's reference/candidate IQRs are 9.4380/9.3543 us in round one and
8.0003/9.5103 us in round two, larger than its 0.7085/1.3960 us median changes.
The small Import/Prepare first-use difference is not repaired by this cut.

Retain the architecture because the complete separate source qualifier is gone,
all behavior checks pass and no stable regression is observed. This is a
responsibility simplification without a measured latency gain. No additional
complete110/RSS/package campaign is claimed for this intermediate source: batch
that final qualification with the required G1 error-detail correction. The last
complete authority remains runtime `11b1c976`, with seven repeated timing paths
over 3x and all five RSS ratios below 3x. The original goal is unchanged.

Local receipts use `target/review/format-depth-execution/selected-source-single-pass-20261119-`:
the initial `verification.json`, successful `retry2-verification.json`, source
freezes, candidate/reference manifests, `ordinary-summary.json` and the four
`affected-*/report.json` collections. Both verification runners and the collector
are terminal; all task agents are closed.

U9 and the original complete timing/RSS goal remain active.
