# Reject shared JSON member tags as a standalone optimization

The three-file candidate passes 564 glTF tests, strict all-target/all-feature
glTF Clippy and workspace formatting. Two ordinary paired rounds establish
**zero repeated gains and zero repeated regressions** across the fixed 55 memory
paths and eight additional declaration-scaling paths. Reject this standalone
candidate and restore its three owned paths exactly. Runtime remains `635b94a`.

The scanner already classifies fixed source-map keys after complete JSON key
admission. The candidate retains that result in each existing indexed value and
shares one closed 119-name enum with the typed decoder. Unknown keys use absence,
never an equal catch-all tag. Fixed decoder queries compare the retained tag
instead of constructing `DecodedScalars` and decoding the same candidate key
again. Dynamic attribute names, string values, duplicate-key identity, raw ranges
and source-site whitelists remain on their original paths. The old generic
decoded-key comparison is deleted. No hash backend, directory, parser mode,
one-pass schema projection or work-batching change is included.

Each visited candidate retains its original work admission before comparison;
object checks, sibling traversal and schema query order are unchanged. Added
checks exercise escaped fixed keys, case/suffix/Unicode/overlong near misses,
index propagation, raw ranges, unknown names and array-element absence. The
existing repeated escaped-query budget test additionally checks the original
exact per-query cost. These verify behavior, not performance or storage layout.

Use the same absolute isolated build path, Rust 1.95.0, O3, ThinLTO, one codegen
unit, System allocation and unwind as the accepted dense-extraction reference.
Each endpoint uses 20 fresh children and three excluded warmups. Round one runs
reference then candidate; round two reverses them. Both engines retain the
normal semantic, source-input and precision validation. Cargo/tests do not
overlap collection. An improvement must have the same direction in both rounds
and exceed both variants' IQRs in each round.

Selected memory-import medians, in microseconds; delta is candidate minus
reference. Assimp is the candidate round's independently measured 6.0.6 result.

| Input | Round | Before | Candidate | Delta | Assimp | Candidate / Assimp |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| GLB32 | 1 | 497.125 | 496.438 | -0.688 | 161.645 | 3.071 |
| GLB32 | 2 | 489.209 | 496.250 | +7.042 | 157.792 | 3.145 |
| Shared1024 | 1 | 5,734.021 | 5,537.251 | -196.770 | 728.000 | 7.606 |
| Shared1024 | 2 | 5,769.875 | 5,612.292 | -157.583 | 730.875 | 7.679 |
| Unique256 | 1 | 4,735.708 | 4,582.749 | -152.959 | 1,135.188 | 4.037 |
| Unique256 | 2 | 4,682.104 | 4,605.500 | -76.604 | 1,149.979 | 4.005 |

The larger cases show nominal reductions, but none separate from both IQRs in
both rounds. Shared256 instead has nominal increases of 53.125 / 92.438 us,
also without repeated separation. These results do not prove zero CPU cost for
key decoding. They show that removing it alone has not earned the added
representation and classifier under the endpoint protocol. Do not retain the
candidate as an assumed future optimization.

The next diagnosis should examine remaining repeated traversal and per-candidate
service admissions, and the actual price of syntax admission itself. Expanding
the shared enum, changing the scalar equality branch again, or retrying the
rejected SHA input-span buffering does not address those larger questions.
Successful source semantics, real resource guards and host terminal precedence
remain obligations; obsolete token or field-lookup transcripts do not justify
preserving unnecessary passes.

The full 126 before/after rows are in
`2026-11-12-json-member-tags-lanes.csv`. Build inputs, verification logs, paired
reports, the rejected patch and the exact restoration decision are under
`target/review/format-depth-execution/json-member-tags-*`.
The candidate executable SHA-256 is
`b6bd88514cfb85a818ad307b9fa2b11d56a9611daf00e0ed5723db19a2b2f3fb`;
the accepted reference executable SHA-256 is
`0df479ee13cb776b8ff2e7098d00fd0867cfaf1138fd14cc276481a1f0eff9c1`.
This subset experiment replaces neither the last full 110-path qualification
nor its separate five RSS measurements. The 1.2-times latency target remains open.
