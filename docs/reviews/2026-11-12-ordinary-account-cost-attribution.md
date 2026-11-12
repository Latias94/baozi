# Locate record parsing and concrete domain costs after account simplification

Source is clean `bd392e9e3110cebfb7f8e9b3ad93e5736dcc6345`; its ordinary release remains
`a80a3b80aaae771a999053af5ee6055a1380377c763d1fbd0d89735abcad7362`. Its accepted two full
110-path rounds, comparisons and RSS appear in [the account report](2026-11-12-ordinary-physical-account.md).
This separate executable adds 32 coarse clocks, plus the original outer clocks. It is diagnostic
only and establishes no release speedup or Baozi/Assimp ratio.

## Executed method

Use the identical isolated build source, Rust 1.95.0 release O3/ThinLTO/one codegen unit/System/unwind.
Prime only diagnostic clock/TLS initialization. Rotate four original pipeline cases through 23 fresh
children each, excluding the first three repetitions and retaining 20. Every one of the 92 original
output/precision validations succeeds. Cargo/tests/other samplers do not overlap. Only isolated
instrumentation changes; the builder restores all 1,666 baseline source hashes afterward.

The collector first fails before launching any child because a copied assignment replaced its corpus
dictionary. Restore that dictionary and its separate case list, then collect all 92 children. The
failure is recorded separately; no production source or measured child was changed.

The [154-row export](2026-11-12-ordinary-account-cost-spans.csv) includes every measured span and
each per-child residual. These are nested inclusive intervals. Subtraction uses each same child
before summarizing; never subtract independently summarized medians or add overlapping intervals.
Clock/code-placement effects and cold first-use remain limitations. Values below are microseconds:

| Case | Whole import | OBJ records | Core tables | Core geometry | Core profile | Remaining relations |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| stl-repeated-1 | 103.334 | 0.000 | 35.584 | 7.063 | 9.959 | 2.750 |
| obj-repeated-16384 | 2691.271 | 1675.500 | 103.229 | 62.792 | 13.021 | 3.458 |
| obj-grid-128 | 14211.521 | 9088.771 | 1282.104 | 1237.438 | 15.521 | 5.021 |
| gltf-shared-32 | 538.896 | 0.000 | 92.042 | 35.729 | 25.729 | 13.146 |

| Case | Parser excluding completion | Completion excluding publication |
| --- | ---: | ---: |
| stl-repeated-1 | 23.230 | 6.375 |
| obj-repeated-16384 | 2479.916 | 9.709 |
| obj-grid-128 | 12205.042 | 12.124 |
| gltf-shared-32 | 386.833 | 0.334 |

## Decision

Grid128 spends about 9.09 ms inside record parsing and 1.28 ms in concrete tables; the remaining
relation closure is about 5 us and profile construction about 15.5 us. A large profile-default
representation rewrite cannot remove the several-millisecond grid gap. Keep it as an API/storage
opportunity rather than the immediate timing intervention. The duplicated detection candidate vector
is also a small startup item. Do not treat either entire prefix as removable.

The next bounded experiment uses the existing document-owned 64-token scan batch as the actual
short-record view. Current `obj.rs::tokenize` always copies that batch into a separately metered
token vector, then immediately reads the same token descriptors in `parse_line`. All ordinary short
records fit in the already-existing batch. Spill only actual longer records into the existing vector.
Preserve token/decode admissions at each real 64-token boundary, max-token-byte checks, source columns,
UTF-8 recovery scopes, comments, polygon/point/line grammar and long-record storage/cancellation. This
is one native inline/spilled data representation, with no new executor, policy, dependency or proof.
The source finding establishes a concrete duplicate, not its speed. Test and compare the normal
release against `bd392e9` before keeping it.

Small STL still spans real decoding/authoring, profile and all domain writers; shared GLB remains
dominated by the format callback outside common completion. This capture does not attribute those
format-internal costs further or justify removing source facts, validation or accounting wholesale.

Local receipts use `ordinary-account-current-cost-*` in `target/review/format-depth-execution/`.
Diagnostic binary SHA-256: `08ed0b9df01aa61d55fcf6543133926ffa26d4f2e4cbf569545dbd92233a786a`.
