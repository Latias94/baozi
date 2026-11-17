# Check appearance semantics at their actual construction owner

Material and texture-binding authoring values now establish their semantic invariant
at every construction entrance. The initial appearance writer no longer repeats
those same checks. Remove the two unchecked internal constructors and the two
unreachable initial-writer/Scene semantic error variants, with their projections.
Names, bounded writes, resource references, material-local binding authority and
actual destination relations retain their original owners.

The [bounded plan](../plans/2026-11-18-checked-appearance-input-plan.md) owns this
cut. Reference runtime is `c15490b6`, qualified at `67ef5b93`; the intervening
`4c3da7a5` records the retired empty-motion trial and changes no accepted runtime.
The normal candidate is `ff80882c`. Assimp stays6.0.6 at
`a79ff6bbce54d3e01186a918dc6374ed55317426`. Both reversed original32 comparisons
establish **zero stable gains and zero stable regressions** under the existing
screen. Retain the actual invariant/deletion improvement without a speedup claim.

## Close the entrance before removing the recheck

Both public `try_from_parts` methods already validated semantic components, but
the wider internal `new` methods could create unchecked authoring values. Every
one of the 43 discovered callers of those methods was an internal fixture/test
expression. Such expressions do not establish a published compatibility contract.

Replace each with the same store-visible, fallible `try_from_semantics` owner.
It invokes the original validator and constructs the value only on success;
the existing public `try_from_parts` delegates to it. Semantic fields stay private,
derives preserve values, getters are immutable and `with_name` changes only the
borrowed name. There is no default/deserialization entrance, mutable semantic
accessor, unchecked fixture constructor, trusted flag, proof token or alternative
checking mode.

The writer keeps one actual action for each row, its exact payload/text capacity,
material-name validation and original error coordinates. Its identical calls to
`validate_material_semantics` and `validate_texture_binding_semantics` disappear.
Retire `InvalidBindingSemantics` and `InvalidMaterialSemantics` from the internal
writer error and public `SceneValidationError`, including domain/code/projection
arms. The original `AppearanceBuildError` detail remains at the real constructor.
This pre-release enum removal is intentional; no compatibility variant or version
increment is introduced.

Material binding ranges, texture/image/sampler bounds and conflicting roles remain
destination relations. Names can still be supplied after checked semantic assembly
and remain writer failures. Transformation checks in actual edits remain. Numeric
values, optional factor presence, signed zero, source keys, UV indices, precision,
budgets, cancellation, first cause, physical lifetime and rollback do not change.

## Tests and review

The seven fixture files migrate valid values through checked construction.
Four distinct binding-rule failures compare complete constructor errors for
color interpretation, lane count, strength and blend. The missing-factor-group
case likewise compares its full error at construction. Their old invalid-writer
setup and impossible completion-count assertions disappear. Name limits and
coordinates, reference/authority failures, actual work, cancellation, retained
bytes, snapshots and source lifetimes keep their real writer/relation assertions.

The parent reviews every fixture diff and all production changes. One independent
bounded correctness/simplification review finds no confirmed defect, safe bypass,
lost actual error source, invalidated valid fixture or incorrect new documentation.
That review is a source inspection of fourteen tracked paths, not a full review
workflow or runtime qualification. Its formatting/concurrency limits remain in the
original receipt; the parent associates the final tested source separately.

On unchanged frozen source, Rust1.95 passes:

- Core all-features nextest:749 passed, four existing skips.
- Workspace all-features nextest:2,931 passed, six existing skips.
- Workspace all-features doctests:29 passed.
- Workspace all-target/all-feature Clippy with `-D warnings`, fmt and diff checks.
- Assets145/one skip; Scene10, including the independent format.
- Fuzz library16; all fuzz binaries compile.

The existing workspace skips are the four manual Core probes
`independent_indexed_primitive_buffers_scale`,
`shared_eight_mib_points_payload_node_edit_scale`,
`shared_encoded_image_payload_space_edit_scale` and
`influence_and_metadata_validation_scale`, plus PostProcess's
`repeated_triangles_separate_kernel_and_position_reads_from_operation_cost`
and `direct_action_executor_with_empty_actions_preserves_exact_work_usage`.
Assets retains the manual `generated_v1_scale_workflows` skip. The direct glTF
consumer retains `export_validator_fixtures`, which exports bytes for a separate
official-validator run; this qualification does not claim that external run.

The actual offline package rehearsal passes. Ten archives contain exactly616
matching Rust members:443 source and173 integration-test/example/benchmark files.
All ten README files also match. Twelve extracted-package feature configurations
build and execute; the independent format/application passes eight, and direct
glTF conformance passes eight with one documented skip. Pinned Assimp controls
pass ten F32 and seven F64 CTest cases. All1,070 frozen qualification inputs and
605 ordinary runtime inputs remain unchanged through qualification.

## Same ordinary comparison and uncertainty

Use the original caller, models, fields, precision, normal policy, endpoint clocks,
billion-unit allowance and Rust1.95/O3/ThinLTO/CGU1/System/unwind compilation.
The builder restores only the established isolated source. All agents, toolchains
and package consumers end before timing. Round one samples reference then candidate;
round two reverses the order. Each path/engine retains twenty successful fresh
children after three excluded warmup pairs. Every original model/precision oracle
passes in all four32-path reports.

Microseconds, round one / round two:

| Memory Import | Reference Baozi | Checked-input Baozi | Same candidate-run Assimp |
| --- | ---: | ---: | ---: |
| OBJ1 | 107.3330 / 110.5835 | 113.4165 / 114.1460 | 832.0210 / 785.0210 |
| STL1 | 57.4580 / 57.8750 | 63.3960 / 58.8125 | 17.4375 / 13.8755 |
| GLB32 | 252.0625 / 280.7920 | 272.5625 / 310.4170 | 151.9380 / 176.1665 |
| PLY F64 neighbors | 79.2920 / 81.1040 | 88.8750 / 81.4165 | 133.1245 / 130.0625 |

No path changes by at least one microsecond beyond both sides' IQR in the same
direction in both rounds. The [64-row paired CSV](2026-11-18-checked-appearance-input-paired.csv)
retains all values, including GLB32's nominal increases20.5000/29.6250us.
Its reference IQRs are68.73925/56.78075us and candidate IQRs72.9370/57.69825us.
The screen establishes neither a stable regression nor equivalence; it must not
be summarized as proof that latency is unchanged. No gain is claimed. The normal
executables both occupy5,426,592 bytes; file size supplies no speed evidence.

## Complete current-source outcome

Two subsequent original fourteen-case/110-path rounds pass every original oracle
under the same fresh-child protocol and source checks. They qualify absolute
current performance, rather than attributing gains to this cut.

Microseconds, round one / round two:

| Original endpoint | Baozi | Assimp | Baozi / Assimp |
| --- | ---: | ---: | ---: |
| OBJ1 Prepare, file | 31.7295 / 34.4375 | 4.6040 / 5.2085 | 6.892 / 6.612 |
| OBJ1 Prepare, memory | 30.0620 / 32.7920 | 5.0210 / 5.0835 | 5.987 / 6.451 |
| STL1 Import, memory | 67.6045 / 72.5835 | 15.5835 / 16.1880 | 4.338 / 4.484 |
| STL1 Extract, memory | 0.9795 / 1.1665 | 0.4585 / 0.5000 | 2.136 / 2.333 |
| GLB32 Import, memory | 235.2500 / 287.8960 | 147.4585 / 160.2290 | 1.595 / 1.797 |
| Grid128 Pipeline, memory | 10,312.7500 / 10,373.0205 | 8,584.4375 / 8,561.3335 | 1.201 / 1.212 |
| OBJ16384 Extract, memory | 40.9165 / 41.7915 | 180.8335 / 175.7500 | 0.226 / 0.238 |

Each round has58 paths faster than Assimp. There are40/44 paths above1.2x, with40
repeated identities. The same three paths exceed3x in both:OBJ1 Prepare file/memory
and STL1 memory Import. The [220-row complete CSV](2026-11-18-checked-appearance-input-complete-lanes.csv)
retains all medians, IQRs and unrounded ratios. The original timing goal is unmet.

The unchanged five-case Darwin whole-child peak method retains three successful
children per engine, no warmups and the original Pipeline endpoint. MiB:

| Input | Baozi | Assimp | Ratio |
| --- | ---: | ---: | ---: |
| OBJ16384 | 14.938 | 25.641 | 0.583 |
| Grid128 | 24.234 | 36.297 | 0.668 |
| GLB32 | 4.609 | 2.906 | 1.586 |
| PLY F64 neighbors | 3.547 | 4.266 | 0.832 |
| STL1024 | 3.609 | 2.688 | 1.343 |

All five pass the original3x requirement. These whole-child peaks establish no
isolated heap or stable process-memory saving from the semantic check deletion.
GLB32 and STL1024 remain above the1.2x aspiration.
The [RSS CSV](2026-11-18-checked-appearance-input-rss.csv) retains original bytes.

| Exact ordinary executable | SHA-256 |
| --- | --- |
| Reference | `50bdd194cc51a6a3209be0c9d1c366232d9d45dff2a92cff3a476365920152c5` |
| Checked-input candidate | `ff80882cb2880d41ee9cd21658cd64353aa1d538b640eccc9be300d59f069470` |

This closes one real shared invariant/deletion cut. It does not establish the
principal first-use cause or a stable elapsed improvement. Machine-local
`checked-appearance-input-20261118-*` retains exact source/build/review associations,
all executed checks, actual archive members and original comparisons. Parent U9,
the original timing goal and the1.2x aspiration remain active. No push, PR or
upload occurs.
