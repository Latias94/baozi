# Reject source-ordered final-parent construction

Replacing two intermediate glTF owner/source representations does not establish a repeatable
improvement on the affected public endpoints. The candidate passes all 546 glTF nextest cases,
strict all-target/all-feature package Clippy and workspace fmt, but neither GLB1, GLB8 nor GLB32
import/pipeline improves beyond both compared IQRs in both ordinary rounds. Restore only its
eight owned paths after verifying the frozen candidate hashes. Accepted runtime remains `f3fb9ac`.

The rejected implementation removes `OwnerSourceRun`, selected-ordinal transfers, append ranges,
their lookup directory, and normalized's second owner-parent assembly. It records direct uses,
shares only the actual Buffer→View→Accessor dependencies, and distributes sources into final parent
slices in two count/fill passes. Existing semantic roles, resource prefixes, source IDs, raw locators,
extras and generated/default operation parents remain exact. The independent static role review
finds no regression; executed sparse/animation/lifetime/budget/cancellation and the original literal
32-primitive relation tests pass. The new sparse fixture initially lacks mandatory POSITION bounds;
add those test bounds without weakening production validation. Delete the unused old animation
count helper in the candidate as well. That entire candidate is subsequently withdrawn.

Observed GLB32 populations match the source analysis: 46 selected source heads, 136 owners,
362 direct uses, eight dependency edges, four Accessor and four View row reads, 810 use visits
per distribution pass, 714 distinct raw pairs per pass, and 849 initialized final parent values.
The old 810 scratch appends, 714 transfers and 130 owner sorts disappear, but the graph, two
traversals, stamps, safe scatter initialization and simultaneous graph/output storage are real new
costs. Counts of different actions are not a time saving. No RSS improvement is established.

## Ordinary comparison

Build reference and candidate at the same absolute isolated source path using Rust 1.95.0,
O3/ThinLTO/one-codegen-unit/System/unwind. Verify and restore all 1,666 isolated baseline source
inputs. Run every existing 55 memory endpoint twice, reversing variant order in round two.
Each engine/path has 20 retained fresh children plus three excluded warmups. All original
geometry/precision checks pass, with no Cargo, tests or sampler overlapping collection. The
[110-row export](2026-11-12-source-ordered-association-lanes.csv) includes every median, delta,
IQR and ratio. These are paired candidate/reference observations, separate from the last complete
[110-path qualification](2026-11-12-object-key-stack.md).

Microseconds:

| Input / endpoint | Reference R1/R2 | Candidate R1/R2 | Delta R1/R2 | Candidate Assimp R1/R2 | Ratio R1/R2 |
| --- | ---: | ---: | ---: | ---: | ---: |
|GLB1 / import|292.146/281.416|286.229/293.625|−5.916/+12.209|132.042/134.792|2.168/2.178|
|GLB8 / import|348.312/332.833|372.292/331.625|+23.980/−1.208|144.833/138.708|2.570/2.391|
|GLB32 / import|495.479/530.667|509.771/530.333|+14.291/−0.334|169.938/157.416|3.000/3.369|
|GLB32 / pipeline|606.771/608.105|611.917/594.229|+5.146/−13.876|191.792/194.396|3.191/3.057|

There are zero repeated affected-path gains and zero repeated regressions. The one repeated gain
belongs to unchanged OBJ16384 preparation: 1215.375/1220.876 becomes 1172.917/1174.667 us.
It cannot demonstrate an improvement in a glTF-only algorithm; linked-code placement remains a
possible confounder, not a measured causal explanation. Candidate paths above 1.2x number 36/35;
these counts do not meet the target or justify adopting the implementation.

## Consequence

Deleting intermediate storage is insufficient on these endpoints. The candidate still eagerly
materializes the complete per-owner parent union, and its replacement traversal/admission work
can offset eliminated lookup/sort/copy work. The ordinary results do not isolate the exact offset
or establish a faster association phase. Do not repackage the same count/fill graph as another
bookkeeping ABI change.

Continue with two bounded questions: whether the current provenance model can share truthful
declaration dependencies without inventing an operation, and which fine-grained parser work
admissions protect a distinct complexity obligation. The existing service intervention leaves about
250 us of warm GLB32 import even when both control and ledger services are diagnostically omitted;
their complete removal cannot explain the whole gap. A separate schema-key byte-comparison
candidate must retain escaped/Unicode semantics and be tested and measured independently.

The accepted object's whole-workspace follow-up also completes: 2,924 tests pass with six skipped,
30 doctests pass, and strict all-target/all-feature workspace Clippy passes. Those checks belong
to `f3fb9ac`; they do not qualify the withdrawn algorithm for publication. No package, push or PR
is published.

Machine-local receipts and the complete rejected patch use `source-ordered-association-*` under
`target/review/format-depth-execution/`. Candidate executable SHA-256:
`c6025fe6d18b7042021dd7c55a9a93dc05abbebe257bb8fb50658f43ad53dacb`.
