# Let real format and application needs choose the shared interface

The user's 2026-11-13 clarification makes product usefulness and practical extension the objective.
Performance is evidence for finding duplicate work and verifying changes. The earlier 1.2x
aspiration stays visible in numerical reports; a ratio alone does not require another abstraction.
The [parent plan](../plans/2026-11-10-1234-refactor-format-depth-extension-plan.md) now states that
priority explicitly. This checkpoint does not claim comparative usability from a benchmark.

## Lessons from the retained changes

| Development problem | Retained correction | Rule for the next change |
| --- | --- | --- |
| Protocol state outgrew the actual import lifecycle | One ordinary session owns control, budgets, candidate and completion | Model an actual lifetime or transition before adding a token or phase type |
| Fixed import dimensions passed through a general schema/key projection | Use the original operation's concrete Import rows | Share the mechanism that enforces a requirement, rather than its runtime description |
| Intermediate proofs and row mirrors rebuilt facts already established by writers | Check values at their writes and deferred relations against actual tables | Keep distinct source facts; remove repeated certificates and layout proofs |
| Reports accumulated replay machinery without an application consumer | Retain actual resources, origins and requests; remove transcript/hash proof products | An observation needs a real use; auditability does not require replay infrastructure |
| Parsing was organized around a generic structural index and later replay | glTF builds typed declarations from the Reader's current event | Choose an intermediate representation for its consumers, not for an imagined generic parser |
| Presentation state existed with no observer | Poll actual control without maintaining invisible progress history | Cancellation is an execution responsibility; presentation state belongs to an observer |
| Submission-only numerical pools duplicated final storage | Read bounded native scalars through the existing checked destination writer | Generalize the common ownership boundary only after complete calls from two real adapters |
| One format error type specialized unrelated construction algorithms | Keep typed source errors in geometry, with concrete common construction roots | Carry a type only through the work whose behavior depends on it |
| Replacing small ranges with large per-field readers increased peak heap | Reuse actual glTF Accessor/role bindings and retain dynamic cursor/extrema only in the active extraction | Price metadata, its lifetime and capacity growth alongside the payload copy being removed |

These principles have different scopes. The session and destination checks are common mechanisms.
glTF JSON, Accessor normalization and sparse rules remain private format behavior. Their measured
cost does not make them public concepts.

## Check the actual data shapes before changing construction

glTF previously decoded complete base geometry into F32/U32 transport pools whose only downstream
consumer reconstructed slices for final Core copying. The independent binary fixture likewise
collected three complete numerical vectors. Both now use synchronous `GeometryValueSource<T, E>`
reads into the original checked geometry writer. PLY still collects row-ordered mixed properties
and variable-length face lists in its actual accumulators and uses the slice constructors. All
three routes reach the same finite/index/cardinality and final-ownership checks.

Assimp 6.0.6's [glTF importer](../../repo-ref/assimp/code/AssetLib/glTF2/glTF2Importer.cpp) extracts
into actual `aiMesh` arrays. Its [PLY loader](../../repo-ref/assimp/code/AssetLib/Ply/PlyLoader.cpp)
also writes actual mesh arrays while interpreting PLY properties. These are useful ownership
references. Baozi adopts the source-to-destination direction while preserving its Face/Corner
model, explicit scalar widths, fallible storage and cooperative cancellation. JSON conversion,
normalization, sparse rules and Accessor identity remain glTF responsibilities.

The complete calls resolve the original interface questions: outer immutable buffer owners live
through synchronous submission; source reads and final writes use the original operation without
recursive ParseContext entry; bounded original format failures leave the checked writer by value.
Final tables and Scene retain no source borrow or error type. The new source has no full decoded
cache, credit/permit protocol or mutable final-vector escape. A narrow storage-only loan captures
format failure after body execution has stopped, under the existing storage and control limits.

Actual measurement required two corrections before retention. Typed source errors initially
specialized large common builders; concrete Import head/tail roots now share those algorithms.
Large per-field reader metadata initially outweighed the deleted pools in Shared1024; glTF now
reuses only the same actual Accessor plus interpretation/role. Final field payloads remain
independent. The corrected timings show no repeated gain or regression beyond both endpoint
IQRs. Shared1024 requested heap peak falls by 169,120 bytes, while Unique256 rises by 273,632
bytes. These tradeoffs belong in the final source qualification, rather than a speedup claim.

The private glTF byte-binding step is complete in `b665e77`: `document::read::bind` returns a
bounded `GltfFailure`; its parser adapter captures that failure through the existing host boundary.
All 535 glTF tests, strict affected Clippy and formatting pass on Rust 1.95. No public interface,
decoding mathematics, accounting unit or performance claim changes in that commit.

## Existing finite product evidence

A bounded independent source audit maps the accepted requirements to actual assertions. This
table identifies those assertions; a source read alone is not an executed test result.

| Requirement | Concrete current evidence |
| --- | --- |
| R1–R2: four production formats, exact attribute keys and truthful STL facets | Scene consumer's explicit format set; STL `facet_domains`; glTF `custom_attributes` |
| R3–R4: mixed OBJ objects, ordered partitions and finite MTL roles | OBJ `mixed_primitives`, `object_identity`, `vertex_colors`, `texture_roles`, `material_sources` |
| R5 / AE2: PLY precision, Face fields and Corner seams through triangulation | Facade [`format_domain_postprocess`](../../crates/baozi/tests/format_domain_postprocess.rs), including second-polygon rejection with the original Scene intact |
| R6: exact glTF custom fields and bounded indexed sets | glTF `custom_attributes`, `attribute_sets` and real sparse/accessor limits |
| R7 / AE4: independent extension and nested declaring-resource IO | [`external_format`](../../tools/consumers/scene/tests/external_format.rs): dynamic binary values, typed option, one image acquisition and detached buffers after all owners drop |
| R8 / AE1: selected OBJ edits preserve partitions, siblings and Corner origins | [`selected_obj_depth`](../../tools/consumers/assets/tests/selected_obj_depth.rs) |
| R8 / AE3: selected glTF, two skins, sparse morphs, animation and custom fields | [`deformation_seams`](../../tools/consumers/assets/tests/deformation_seams.rs), `selected_gltf_depth_survives_topology_only_preparation_and_detached_buffers` |
| R9: typed failures and atomic rejected edits | Independent-format failure/cancellation cases, facade PLY rejection and existing typed postprocess error tests |

The audit finds no new admitted R1–R8 behavior gap in this bounded scope. It does identify an
evidence limit: downstream Joined cases do not force the publication class/code branch end to
end. Existing internal constructed-failure tests cover its projection; final cancellation has a
separate real external-format assertion. Do not fabricate a production failure hook merely to
turn that distinction into another framework.

Two format-author costs remain visible: arranging bounded semantic work, and connecting flat
table IDs/ranges and borrow lifetimes. Address a demonstrated caller edit before replacing these
with another general builder. The [onboarding guide](../contributing/format-onboarding.md) now
starts from the actual independent adapter and explains which responsibilities belong to each
layer. Current-source execution and package evidence remain separate from this source assessment.


The [complete numerical source qualification](2026-11-13-direct-numeric-sources.md) now supplies
executed final-source behavior and archive evidence for this interface cut, plus24 paired timing
rows,220 complete comparison rows and five separate RSS observations. It records the final
Unique256 timing correction and the concrete remaining per-binding metadata lifecycle. The later
[active-reader qualification](2026-11-13-gltf-active-reader.md) implements that format-local lifetime
correction, saving112KiB of requested peak heap in Unique256 without a repeated ordinary timing
change. The final source passes the full2,871-test workspace, consumers and ten actual archives
with445 exact Rust members. Its full110 timing and separate RSS observations remain explicit;
this evidence establishes the stated finite behavior and interfaces, not universal performance or
comparative usability.

The [final acceptance mapping](2026-11-13-format-depth-acceptance.md) checks the literal R1–R11
and AE1–AE4 assertions against the actual final execution and archive records. It finds no missing
required product behavior or command in the stated Mac scope and closes the last current-document
identifier. It keeps the bounded publication-branch evidence, other-platform limits and 18 repeated
timing breaches explicit. The overall active goal is not marked complete by this finite audit.
