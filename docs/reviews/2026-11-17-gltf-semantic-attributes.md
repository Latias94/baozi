# Give glTF attributes their actual semantic owners

glTF declarations now store POSITION, NORMAL and TANGENT directly in optional
accessor slots. Indexed and custom attributes use one document-owned metered
table, with a sorted range per primitive. The former per-primitive general
attribute container and redundant semantic duplicate scan are removed.

The paired complete caller shows another small, stable GLB32 subsequent-call
gain: 80.771/81.917 microseconds becomes 78.958/78.667 microseconds. First-call
improvement is not established, and the broader performance goal remains open.

## Responsibility removed

The actual consumers need fixed-slot access, complete enumeration, numeric
set ordering and exact custom names. They do not require a separately owned
general map for each primitive.

The local pinned Assimp 6.0.6 reference also organizes attributes by semantic
family in `glTF2Asset.h` and `glTF2Asset.inl`. This change adopts that semantic
model without copying its per-family vector ownership, permissive suffix
parsing, member-order dependence, ignored custom names or fixed output limits.

The remaining variable tail sorts only its own range using the existing
fallible metered sort. Complete private traversal preserves the former
Custom, P/N/T, Color, Texcoord, Joints, Weights order. Authored output retains
P/N/T, UV, color, custom order. Each value keeps its original accessor ID;
tail offsets do not become a new source identity.

The removed equality pass had no distinct protection. The JSON reader rejects
equal decoded object keys before returning an object's end. Indexed semantic
suffixes require canonical decimal spelling, and custom semantics preserve
exact names. Successful semantic decoding is injective. Fixed-slot overwrites
from a duplicate are rejected by the existing JSON authority before the
primitive is accepted. No replacement bitset, hash table or validation pass
is added.

Global reference/quantization/POSITION checks, selected-only density and
influence pairing, limits before dependency I/O, source origins, checked
numeric reads, real allocation admission and cancellation remain. The old
test-only pair-loop cancellation hook moves to actual variable-tail sorting.
Its `WEIGHTS_0511` fixture now correctly describes invalid spelling.

## Behavior and review

glTF all-features nextest passes **541/541**, including two new behavior tests:

- Raw fixed, indexed and custom attribute duplicates retain the exact later
  JSON-key error range, including escaped names and glTF/GLB raw offsets.
- Reordered P/N/T, eleven UV/color sets and exact custom fields retain their
  complete public order and values across adjacent primitives and meshes,
  including a primitive with no variable tail.

Existing high-set influence, omitted-resource, custom-source, exact-budget,
precision and bounded-cancellation tests remain. Assets pass **145**, with
one existing skip; fuzz library tests pass **16/16** and all fuzz binaries
compile. Strict format Clippy, formatting and diff checks pass.

A bounded independent correctness review finds zero confirmed issues.
Its twelve source hashes match the tested and measured files. The completed
report is read and the agent is closed before collection. This is a scoped
source review, not a new whole-workspace qualification.

## Absolute paired measurements

Compare the saved [flat-normalized-geometry](2026-11-17-flat-gltf-normalized-geometry.md)
caller with the same-path release candidate: unchanged Rust 1.95 profile,
dependencies, original GLB inputs and complete endpoint. Each case/variant/round
uses 23 fresh children, excluding three and retaining twenty. Each child
performs first, four excluded, 128 subsequent and last complete calls.
The second round reverses variant and case order.

All **184 children, 24,656 complete calls and 368 first/last semantic and
precision checks pass**. Non-time summaries match, including reported import
work of 362 for GLB1 and 1,805 for GLB32.

Microseconds, round one / round two:

| Input and call | Reference | Semantic owners |
|---|---:|---:|
| GLB1 first | 130.459 / 130.605 | 133.187 / 131.375 |
| GLB1 subsequent | 23.261 / 23.125 | 23.105 / 23.125 |
| GLB32 first | 213.584 / 209.271 | 208.000 / 226.063 |
| GLB32 subsequent | 80.771 / 81.917 | 78.958 / 78.667 |

GLB32 subsequent reductions are **1.813/3.250 microseconds, 2.24%/3.97%**.
Reference IQRs are 1.740/0.995 microseconds; candidate IQRs are 1.052/2.510.
Both reductions exceed one microsecond and both corresponding IQRs.
No other series qualifies in both rounds, and none establishes a stable
regression. The [CSV](2026-11-17-gltf-semantic-attributes.csv) retains all
first/subsequent/last medians and IQRs.

These are private diagnostic results. Different collection packets have
different absolute baseline times; do not add their reductions. Assimp is
not retimed, and ordinary 110-path/RSS/package qualification is not replaced.

Reference SHA-256:
`a8f61f8e5909f108c60e1f4cdff8110b44935f086b44ac5ad37152cbd93c7dee`.
Candidate SHA-256:
`7eea0b02ec529637dc335324afa16bd6ae8d5a85077c72b495948c75e49484a9`.
Machine-local `gltf-semantic-attributes-20261117-*` keeps the 1,073-input
manifest, review, checks, build and complete comparison observations.
All Baozi-owned contracts remain v1. No compatibility codec or public
authoring interface is introduced.
