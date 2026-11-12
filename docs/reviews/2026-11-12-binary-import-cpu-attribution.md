# Attribute current shared GLB and tiny binary STL CPU

Use the same public import-and-drop caller with binary inputs, the accepted ASCII-block source
(now `6ad747d`) and Rust 1.95.0 O3/ThinLTO/one-codegen-unit/System/unwind plus line-table symbols.
At capture time HEAD was `ed58e51` with the one-file ASCII change; its exact measured text hash is
`16b77ce4e6f3be7a36585e7c7deefc313e6f9c2336c29a4195fd2d14cccf1d39`, now committed unchanged.
Each fresh process warms one successful import, loops seven seconds and takes a five-second/1ms
native sample. No Cargo/tests/other sampler overlaps. These are hot CPU attribution observations,
not fresh-child timings or new Baozi/Assimp ratios. Original full output/precision qualification
belongs to the [complete current comparison](2026-11-12-text-ascii-block.md).

GLB32 is 3,012 bytes. The two loops complete 24,030/25,098 successful imports; 3,483/3,711 sampled
leaves sum exactly to their roots. Disjoint exclusive leaf groups:

| GLB32 group | Round 1 | Round 2 |
| --- | ---: | ---: |
| Direct parser charge/poll plus service-admission body |29.54%|27.11%|
| JSON scanning and document decoding |11.48%|10.89%|
| Selected source-profile work and fallible sorting |9.73%|9.97%|
| Other, including construction and physical admission |49.24%|52.03%|

The service group includes only actual leaf bodies in `ParseContext::{charge,charge_batch,poll}`
and `admit_service_work`; descendant execution/allocation leaves remain in other. It is neither
the complete service cost nor a removable fraction. JSON/provenance names can inline, so these
narrow groups do not assign every caller instruction. The material point is that shared GLB has a
different cost balance from OBJ: its parser service entries alone consume more CPU than the
named JSON decoder leaves. Price those calls and native grouping before replacing a JSON parser.
Do not project the earlier OBJ record-service intervention's savings onto this format.

Binary STL1 is 134 bytes. Two loops complete 520,109/526,244 successful imports, with 3,675/3,666
sampled leaves. The same parser-service leaf group is 1.12%/1.17%; it is not a large hot STL target.
Its ordinary cold-child import remains 124.937/109.376 us versus Assimp 15.542/15.666 us. These hot
loops do not reproduce code first-touch, page faults, independent importer startup or the normal
cold-child boundary. The earlier executable first-touch diagnosis already identifies that separate
risk; the present loop throughput is not a qualified latency replacement or proof it is solved.

A bounded source audit confirms pure scalar limit comparisons and already admitted vector writes
need no per-element session/terminal preflight: they admit no memory, discover no cancellation and
cannot publish. Actual growth retains issuer ownership and charged capacity; service/poll/source/
evidence/submission/final completion retain the failed-session gates. Test that deletion as a small
contract simplification, then use the normal same-path release comparison to decide its speed.
It does not remove the real charge/poll calls accounting for the GLB service leaf group.

Raw graphs, source, complete leaf/group summaries and receipt:
`.git/baozi-review/format-depth-execution/current-binary-import-profile/`.
Diagnostic executable SHA-256:
`efbeb61a92c513a2825af2ad4dc2275b96a894c3bc564ba39e4d8194c85e9e7d`.
