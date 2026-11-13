# Existing-format depth and extension acceptance at 409802d

The finite format and extension implementation has no confirmed missing behavior in the audited
requirements and acceptance examples. Actual final tests and extracted archives support those
paths. The timing target remains unmet: the same 18 of 110 paths exceed three times Assimp in
both rounds. This audit does not mark the active goal complete.

Runtime source is `409802d81668f40e44bec1cd3341f42d92d98294`. Later `c91ed6f` changes only three
ADRs. All 939 frozen Rust inputs/manifests match exact runtime commit blobs. The ordinary binary
SHA-256 is `ad3bfd1ff68736ea66af018cd569b749002a052fa3ab7461d9a65aeddfe0d5e2`.
An independent read-only audit checks actual assertion bodies, executed log entries, every retained
comparison output, archive hashes and exact source members. It does not rerun the tools or treat
its source reads as runtime tests. The final scope is aarch64-apple-darwin on the stated compilers.

## Requirements and actual evidence

| Requirement | Minimum concrete source-to-reader evidence | Assessment |
| --- | --- | --- |
| R1: four production formats and usable output | Independent Scene consumer checks exact registered IDs under `BAOZI_EXPECT_FORMATS=gltf,obj,ply,stl`, imports bytes and reads output; its external fixture is not a production format | Supported |
| R2: exact keys and truthful STL facets | STL `facet_domains` checks six vertices/two faces, Face normals/colors, exact bits and no authored indices/material; glTF `custom_attributes` distinguishes case, punctuation, namespace and native types after owners drop | Supported |
| R3: OBJ mixed geometry, identity, partitions and colors | `mixed_primitives` checks ordered Points/LineList/TriangleList and no connecting line; `object_identity` preserves red/blue/red partitions and distinct repeated names; `vertex_colors` checks homogeneous division, RGBA presence and no welding | Supported |
| R4: finite MTL bindings and declaring origins | `texture_roles` checks one image/four Diffuse/Specular/Opacity/Height bindings, RGB versus scalar channels, 0.25 height strength, alias replacement and options; `material_sources` defeats an OBJ-relative decoy and preserves statement origins | Supported |
| R5: PLY Face/Corner fields and precision | `face_attributes` checks ASCII and both byte orders, exact F64 values/signed zero and unspecified materials; `corner_texcoords` checks adjacent seams and malformed-cardinality zero publication; AE2 checks the edit | Supported |
| R6: glTF custom fields and resource-bounded sets | `custom_attributes` retains exact names and U16-to-U32 values, dense/sparse sources and selected provenance; `attribute_sets` admits 19 streams/57 cells and rejects gaps, huge suffixes and 18/56 limits before dependency IO | Supported |
| R7: independent public format | The external crate depends on public Core/Import, reads actual F64/U32 byte spans, compiles a typed option, resolves nested host dependencies and submits through the same context. Changing counts/scalars/indices changes the actual output | Supported against checkout and archives |
| R8: domains, precision, owned lifetimes and explicit edits | Joined examples below preserve Corner/Face origins, native bits, final generation IDs and detached output. Core direct-source tests preserve borrowed non-Debug errors, typed short/excess counts and released prior owners | Supported |
| R9: typed failures and failure atomicity | External tests retain exact bad-index/truncation details, dependency context, post-submit failure and final cancellation. PLY and Selected tests retain original Scene/generation on late-target/work/storage rejection. CLI tests distinguish postprocess budgets | Supported with the publication-branch evidence boundary below |
| R10: truthful same-task 6.0.6 measurement | Pinned revision/precision controls, separate F64 PLY, two complete ordinary rounds, exact absolute values/IQRs and five separate RSS observations | Measurement delivery supported; timing ceiling unmet |
| R11: remove replaced paths and update current rules | Built-ins and fixture share unit-returning parse/synchronous submit, private candidate and consuming direct completion. Retired public parser roles, draft, manifest/replay, generic Scene directory/count/proof and old work vocabulary have no current production callers | Production cleanup supported; final checklist name corrected with this audit |

## Joined acceptance examples

| Example | Actual assertions and executed suite |
| --- | --- |
| AE1 | [selected_obj_depth.rs](../../tools/consumers/assets/tests/selected_obj_depth.rs): textured quad, missing-normal triangle, lines and sibling; reverse target order; exact Corner origins, material partitions, unchanged sibling and final-generation IDs; detached output. Executed in assets |
| AE2 | [format_domain_postprocess.rs](../../crates/baozi/tests/format_domain_postprocess.rs): F64 Face/custom values and Corner seam UVs follow real triangulation origins without welding/narrowing. A crossed second polygon rejects with the original generation and all fields. Executed in workspace |
| AE3 | [deformation_seams.rs](../../tools/consumers/assets/tests/deformation_seams.rs): explicitly selected scene 1, nonzero source ordinals, two skins, complete influences, sparse morphs, remapped animation/custom fields and detached output. Executed in assets |
| AE4 | [external_format.rs](../../tools/consumers/scene/tests/external_format.rs): exact primary-to-MTL-to-relative-image opens despite a decoy, one shared encoded image, typed option/zero-IO rejection, precise F64/Corner/index values, and copied buffers after all owners drop. Executed in Scene and archive consumer |

U1's pinned comparator and named RSS method are delivered. U2–U7's shared interface and format
slices are exercised above; U8's joined handoffs and actionable failures are executed. U9's
independent extension, production cleanup, actual package rehearsal and complete measurement
delivery are present. The older timing ceiling remains explicitly unmet; these finite product
facts do not erase it or justify an unlimited ratio-only rewrite.

R9's publication class/code projection is asserted using an internally constructed failure.
It is not a forced end-to-end public publication failure. Real final cancellation is separately
executed through the external format. No missing implementation is demonstrated by that evidence
boundary, and no artificial failure hook or permutation framework is required by this audit.

## Executed final-source qualification

| Check | Actual result |
| --- | --- |
| Rust 1.95 workspace all-feature nextest | 2,871 passed, six existing manual skips, 167 binaries; run `4ce56972-562c-4796-8129-36610341e7f9` |
| Rust 1.95 strict workspace all-target/all-feature Clippy and formatting | Pass |
| Workspace doctests with warnings denied | 29 passed |
| Independent assets consumer | 145 passed, one existing manual scale skip |
| Independent Scene consumer | Nine passed, all four formats and the external parser |
| Fuzz library and binaries | 16 passed; all binaries compile, with no new sanitizer campaign claimed |
| Rust 1.100 | Strict workspace library Clippy and all nine Scene consumer tests pass; no final-source stable full-workspace-test claim |
| Actual archives | Ten crates; all 445 `src/**/*.rs` member sets and bytes match current source. Twelve feature consumers execute, external eight pass, direct glTF eight pass with one existing export-only ignore |
| Assimp controls | Unchanged F32/F64 controls retain their actual 10/7 passing CTest receipts |

Each ordinary round contains 14 cases/110 paths, 20 retained fresh children per engine/path after
three excluded warmups. Each round's 2,200 Baozi and 2,200 Assimp retained outputs succeeds,
including the separate F64 outcomes. Ratios above 1.2 are 55/58 with 55 repeated; ratios above
3 are 18/18 with 18 repeated. All 30 retained outputs in the separate five-case RSS collection
succeed, with all five median ratios below 3. Exact values and dispersion remain in the
[active-reader report](2026-11-13-gltf-active-reader.md) and its two CSV exports. Requested heap,
whole-child RSS and ordinary latency remain separate evidence.

The audit finds no missing mandatory executable command for this final Mac verification scope.
These results do not qualify Linux, Windows/GNU, native-backend, WASM/WASI/browser runtime,
registry publication or platform release. Historical evidence retains its original source/host.

Machine-local evidence under `target/review/format-depth-execution` includes
`direct-numeric-active-reader-final-verification.json`, `-packages-receipt.json`,
`-committed-source-association.json`, both full collector reports and the source freeze.
The full independent read-only receipt is
`.git/baozi-review/format-depth-execution/409802d-product-acceptance-audit.md`; its original
documentation-maintenance observation is closed by the current one-word checklist correction.
