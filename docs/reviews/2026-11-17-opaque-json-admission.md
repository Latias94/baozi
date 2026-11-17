# Keep uninterpreted JSON outside semantic key admission

The glTF reader no longer collects, classifies, compares or sorts keys inside
opaque descendants. Unknown values remain grammar checked; retained extras
keep their exact original bytes, including repeated names. Objects interpreted
by the typed decoder retain the existing direct-member duplicate check.

This removes an expensive responsibility with no consumer. In a complete-import
diagnostic, adding 256 unique opaque members to the unchanged GLB32 model costs
about 289–292 fewer microseconds per subsequent import. The original GLB32
control establishes no stable change. This is a glTF responsibility change,
not a general accounting bypass or a repair for tiny OBJ/STL first use.

## Ownership and retained checks

Each grammar frame starts without semantic key collection. `Decoder::object`
enables the existing checker before requesting its first member. Opaque children
do not inherit that choice; closing them leaves the interpreted parent's keys
intact. Draining a marked object after a deferred content issue retains its
close-time check. There is one checker and one grammar traversal.

Grammar, strict UTF-8, escapes, number syntax, nesting, tokens, actual byte work,
decoded-text admission and bounded byte-window cancellation remain. Input-owned
strings, typed declarations and retained metadata keep their actual allocation
owners. Interpreted duplicate errors retain decoded-name identity and the later
quoted key's exact source range in both glTF and GLB.

The local Assimp 6.0.6 source uses RapidJSON members and ordinary first-member
lookup, with separate attribute traversal. It is not a uniform last-wins model.
Baozi does not introduce that claim either: replacing interpreted fields would
also have to replace their source ordinals, payloads and shared-tail entries.
Opaque data has no such semantic winner to choose.

All Baozi-owned contracts remain v1. The old global opaque-key rejection policy
is removed rather than retained behind an option or compatibility path.

## Complete-import measurements

Use the same uninstrumented private complete caller and Rust
1.95/O3/ThinLTO/CGU1/System/unwind profile as the accepted semantic-owner source.
Each call creates a new importer, input, request, Scene, operation and report.
Only the current format change differs between the saved reference and candidate.
The reference manifest's frozen source bytes identify the accepted `b5ab4949`
implementation; its pre-commit build HEAD is not substituted for that identity.

The control retains the original 3,012-byte GLB32 bytes. Two 9,828-byte cases
append either root extras or an ignored vendor object with the same 256 unique,
reverse-ordered common-prefix keys. JSON padding, GLB length and file hashes are
regenerated; BIN bytes, geometry and the original analytical oracle are unchanged.
Both implementations accept every input. Duplicate-key acceptance is tested
separately and is not used to manufacture a timing comparison.

Each case/variant/round uses 23 fresh children, excluding three and retaining
twenty. A child performs first, four excluded, 128 subsequent and last complete
imports. Round two reverses variant and case order. No agent, build, test or
other sampler runs during collection.

All **276 children, 36,984 complete imports and 552 first/last semantic and
precision boundary checks pass**. Other returned summary fields match across
implementations. The comparison's reported `import_work` remains 1,811 for
plain, 8,656 for extras and 1,812 for vendor; it is not an elapsed-time metric.
All 1,073 frozen inputs remain byte-matched after collection.

Microseconds, round one / round two:

| Input and call | Reference | Scoped key admission |
|---|---:|---:|
| Original geometry, first | 232.876 / 220.167 | 211.896 / 218.709 |
| Original geometry, subsequent | 86.542 / 86.271 | 86.469 / 86.698 |
| 256 extras members, first | 578.875 / 582.938 | 254.375 / 265.521 |
| 256 extras members, subsequent | 422.667 / 423.396 | 132.146 / 131.656 |
| 256 vendor members, first | 557.938 / 553.459 | 242.771 / 257.229 |
| 256 vendor members, subsequent | 403.760 / 404.729 | 114.854 / 114.708 |

Extras subsequent time decreases by 290.521/291.740 microseconds
(68.74%/68.90%); vendor decreases by 288.906/290.021 microseconds
(71.55%/71.66%). Their first, subsequent and last reductions exceed both
corresponding IQRs in both rounds. Plain establishes neither a stable gain nor
a stable regression. The [36-row CSV](2026-11-17-opaque-json-admission.csv)
retains all medians, IQRs and child counts.

These private caller results do not replace the original ordinary CLI matrix,
retime Assimp, isolate a pure sorting price or establish a new whole-child RSS
result. The complete 110-path/RSS/archive authority remains
[`b5ab4949`](2026-11-17-semantic-attributes-qualification.md). Its remaining
OBJ1 Prepare and STL1 Import differences stay open.

## Behavior and source review

Final glTF all-features nextest passes **542/542**. Tests preserve typed and
outer-member duplicate rejection across opaque children, escaped/supplementary
identity, raw glTF/GLB offsets and a real deferred light-content error. Opaque
duplicate extras survive byte-for-byte without creating entities, dependencies
or loss evidence. Malformed opaque syntax, UTF-8, limits and cancellation retain
their original owners.

The old ordered-key work test now exercises an interpreted asset object.
The wide opaque-key test verifies growing actual input work with unchanged key
scratch, rather than requiring storage for the removed semantic interpretation.
The initial failures and the corrected deferred-error fixture remain in the
local verification receipt; production checking was not weakened to satisfy them.

Strict all-target/all-feature glTF Clippy passes. Assets pass **145**, with one
existing skip; fuzz library tests pass **16/16**, all fuzz binaries compile,
and formatting/diff checks pass. A bounded independent read-only correctness
review reports no confirmed defect; its two implementation hashes match the
tested source. The agent is closed before collection. This is a scoped review
and affected-consumer qualification, not a new full-workspace run.

Reference SHA-256:
`7eea0b02ec529637dc335324afa16bd6ae8d5a85077c72b495948c75e49484a9`.
Candidate SHA-256:
`7bd49bd98d78dd8543818889bec2a2bee6960782ad04f6325e01050cd7c7006c`.
Machine-local `opaque-json-admission-20261117-*` retains checks, source hashes,
the generated input manifest, build identity and all complete observations.
No push, PR or package publication is performed.
