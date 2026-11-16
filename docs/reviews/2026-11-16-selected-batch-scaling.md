# Selected edits still copy a whole owner directory for multiple changes

Current production `39bda189` has a concrete shared-architecture scaling issue:
one changed primitive uses direct single-row replacement, while two changed
primitives rebuild every primitive owner slot in the Scene. A bounded public
caller confirms the expected action and memory growth. This does not explain
the original one-primitive OBJ Prepare gap, select a complete replacement, or
establish a source optimization.

The caller imports 32/128/512 independent three-corner OBJ objects with identical
F32 positions, no normals and no Attribute metadata. It then prepares only the
final one or two primitive IDs using public `prepare_triangles`. The clock covers
that call, constant-size resource/identity checks and report destruction. Import
precedes the clock. Each child checks all original Position tuples, topology,
untouched prefixes, generated Normal vectors, final IDs and completed work. Each
row has twenty retained fresh children after three excluded warmups; reverse
series order in round two. All 276 children pass. This is a separate public API
scaling diagnostic, not the original 110-path clock or an Assimp ratio.

| Scene primitives / selected | Prepare us R1 / R2 | IQR us R1 / R2 | Attempted/completed actions | Peak live bytes | Reconstruction work |
| --- | ---: | ---: | ---: | ---: | ---: |
| 32 / 1 | 16.3125 / 16.4170 | 3.3020 / 2.2193 | 32 | 1,168 | 4 |
| 128 / 1 | 16.9795 / 16.5415 | 1.3753 / 1.0413 | 34 | 1,168 | 4 |
| 512 / 1 | 17.6045 / 17.8540 | 2.5630 / 3.7395 | 36 | 1,168 | 4 |
| 32 / 2 | 19.9165 / 19.6670 | 3.9790 / 1.4268 | 99 | 2,592 | 40 |
| 128 / 2 | 21.2500 / 21.0000 | 1.6560 / 1.7395 | 199 | 3,360 | 136 |
| 512 / 2 | 26.3125 / 27.0830 | 6.1558 / 3.2083 | 587 | 6,432 | 520 |

The single-selection lookup grows logarithmically, with constant reconstruction
work/storage. For two changes, reconstruction work is N+8 and the retained owner
directory adds eight bytes per Scene primitive; generated/prepared storage stays
fixed. That confirms an actual representation cost independent of format parsing.
It is not an elapsed-time estimate for its removal or proof that all between-row
differences belong to directory copying.

Assimp's smooth-normal process directly mutates existing mesh owners, but on
postprocess exception its host deletes the Scene. Baozi returns the original
Scene on failure and produces generation-qualified target/field/remap readers.
A valid replacement must explicitly settle bounded, metered publication of many
changed rows or restoration after partial mutation. The current whole-table shape
and private tests demanding `Bulk` are replaceable; those real product capabilities
are not settled by naming an undo guard. No complete batch migration is selected.
The separate direct-node plan removes an import-time permutation; it does not
claim to repair this edit-directory issue or the tiny one-change endpoint.

No production source changes for this measurement. All 936 qualification inputs
match the baseline before and after collection. The disposable caller first fails
to compile because it incorrectly assumes `Importer: Default`; it then uses the
real `Importer::new()?`, builds normally and passes two smoke cases before the
bounded collection. That is a caller correction, not a library defect. The caller
uses Rust 1.95, O3/ThinLTO/CGU1/System/unwind in the shared target. All workers and
build/test/trace jobs have ended before collection. Local
`selected-batch-scaling-20261116-*` preserves exact caller, build failures/success,
all children, binary identity and scalar facts. No new dependency is introduced
to production, no original qualification is relabelled and the parent goal remains
active.
