# Share unchanged edit profile state without claiming a timing gain

Changed Scene edits previously rebuilt the source-origin and metadata descriptor
owner even when every retained record and payload address stayed identical. Share
that actual immutable owner in this case. The eight original affected memory paths
show zero repeatable timing gains and zero repeatable regressions; retain this change
for removing redundant storage construction, not as an explanation of the remaining
Baozi/Assimp latency difference.

## Concrete responsibility change

Profile sources and metadata payloads already have independent physical owners.
The descriptor owner now follows the same rule: retain it when unchanged, rebuild it
when an edit changes actual records. Space conversion leaves all profile addresses
unchanged. Selected edits detect origin deletion and owner movement in their existing
planning passes; the metadata plan exposes its actual owner mapping rather than a
deletion-only predicate. There is no added scan, validation proof, cache, dependency,
public API, format special case or compatibility path.

The existing physical-sharing operation still checks control and account identity.
Final destination profile relations still run, including for shared state. Normal
or tangent replacement still removes generated origins; attribute insertion/removal
still remaps following owners; metadata deletion still compacts its real typed pools.
Scene generation, field precision and failure ownership are unchanged. Test-only
single-owner deletion remains local to metadata compaction tests instead of being a
production generic default.

The pinned Assimp source provides the useful responsibility boundary:
`GenVertexNormalsProcess::GenMeshVertexNormals` updates mesh normal storage and
`MakeLeftHandedProcess::Execute` converts actual affected domains. Neither reconstructs
unaffected metadata. Baozi retains immutable generations and provenance, so existing
physical sharing implements that boundary while preserving destination checks.
This comparison does not authorize removing those additional product contracts.

## Qualification and observed timing

All 58 affected Core edit/metadata tests, 330 Postprocess tests and 145 asset-consumer
tests pass; two Postprocess and one consumer tests remain skipped. Strict Rust 1.95
Core all-target/all-feature Clippy and workspace formatting pass. Existing tests now
verify descriptor-owner pointer identity for triangulation and Space, a distinct
owner for actual remapping/deletion, exact metadata/precision after source-first drop,
and zero live accounts after the last owner. Existing cancellation, host-unwind,
exact-work-ceiling and original-Scene failure checks pass.

Builds, tests and collection run serially. Both workers use Rust 1.95 O3/ThinLTO/
one-codegen-unit/System/unwind at the same absolute source path. Each original
memory path retains twenty fresh engine pairs after three excluded warmups;
source-treatment order reverses in round two. All original analytic and precision
checks pass. This is an affected eight-path comparison, not a new complete 110-path
matrix or whole-process RSS campaign.

Microseconds; values are round 1 / round 2. The
[16-row CSV](2026-11-14-unchanged-profile-state-lanes.csv) retains exact medians,
both IQRs and contemporaneous Assimp values for each source treatment.

| Original endpoint | Reference | Shared state | Assimp in shared-state run |
| --- | ---: | ---: | ---: |
| OBJ1 prepare | 48.6665 / 46.4165 | 42.2085 / 43.438 | 4.979 / 4.979 |
| OBJ1 pipeline | 254.3125 / 253.729 | 247.583 / 249.4165 | 865.917 / 858.6045 |
| OBJ1024 prepare | 108.0205 / 108.3335 | 107.9165 / 103.9995 | 45.2705 / 45.4165 |
| OBJ1024 pipeline | 483.292 / 498.2085 | 487.021 / 486.479 | 1014.688 / 1015.7085 |
| OBJ16384 prepare | 948.125 / 942.771 | 950.6875 / 945.729 | 537.938 / 526.208 |
| OBJ16384 pipeline | 3639.854 / 3595.042 | 3600.0835 / 3586.562 | 3356.792 / 3325.0005 |
| Grid128 prepare | 0.708 / 0.7915 | 0.792 / 0.709 | 31.0 / 30.7915 |
| Grid128 pipeline | 11461.0625 / 11446.708 | 11429.729 / 11463.667 | 8453.8545 / 8443.167 |

None of the sixteen source-treatment differences exceeds both endpoint IQRs.
The small OBJ nominal decrease is not a separated gain. Grid preparation uses the
already accepted preserve-only path and does not exercise changed-profile rewriting.
Do not infer that the entire measured Core interval was redundant, or that a shared
table alone resolves first-use executable/data/allocator effects.

Reference binary SHA-256:
`c11c147eec5cf74e37970af4d4daa7fb8a13b8fcbb117475bcb67768da3ed256`.
Candidate binary SHA-256:
`fe5808f84c3b6426ddbef30c4d5c4fa30b850484ae30bbb0fa12658449a51f31`.
Local `unchanged-profile-state-*` source, build, verification, decision and four raw
comparison receipts live under `target/review/format-depth-execution/`.
The last complete timing/RSS report still belongs to `4e7fa3c`; this narrower
qualification does not close the remaining performance goal.
