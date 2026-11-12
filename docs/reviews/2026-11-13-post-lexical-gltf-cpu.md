# Locate current glTF work after lexical-key sorting

Profile accepted `8e2dbde` before another source change. Two reversed rounds
run GLB32, Unique256, Shared1024 and Object4096 through the existing public
`ImportPlan::read_bytes` caller. Build with Rust 1.95.0, O3, ThinLTO, one
codegen unit, System allocation, unwind and line tables. Each fresh process
imports and drops for seven seconds; collect five seconds of native macOS
samples at 1 ms after the first successful import. All eight loops complete
successfully. No build, test, sampler or collector overlaps another.

These are hot CPU observations. Each loop checks import success and retains
the Scene through its black-box observation, then drops it. It does not repeat
the ordinary collector's full Scene digest check on every iteration. The
accepted version's separate paired/full qualification supplies that evidence.
Loop counts and sample shares do not replace fresh-child latency or an Assimp
comparison.

All exclusive leaves, including small leaves, sum exactly to each root. Assign
shared scalar helpers under visible typed-decoder ancestry to that decoder.
The following regions are disjoint; inlining limits exact source ownership.

| Input | Round | Successful loops | Root samples | JSON syntax | Typed decoder | Other format | Core | Host/drop/other |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| glb32 | 1 | 31,176 | 3,491 | 12.86% | 7.33% | 50.36% | 21.94% | 7.51% |
| glb32 | 2 | 32,761 | 3,705 | 13.50% | 6.88% | 50.80% | 22.86% | 5.96% |
| unique256 | 1 | 1,762 | 3,753 | 32.00% | 7.01% | 42.05% | 15.61% | 3.33% |
| unique256 | 2 | 1,754 | 3,747 | 31.44% | 7.23% | 42.38% | 16.28% | 2.67% |
| shared1024 | 1 | 1,263 | 3,704 | 11.53% | 6.10% | 54.51% | 23.43% | 4.43% |
| shared1024 | 2 | 1,265 | 3,695 | 11.56% | 6.93% | 54.26% | 22.95% | 4.30% |
| objects4096 | 1 | 13,686 | 3,711 | 71.17% | 0.86% | 21.02% | 1.40% | 5.55% |
| objects4096 | 2 | 13,749 | 3,722 | 71.44% | 0.83% | 21.17% | 1.80% | 4.76% |

Visible `scan_string` ancestry accounts for 16.09% / 17.38% of Object4096 roots
and 6.85% / 7.23% of Unique256. Adding separately visible string-length
housekeeping gives unions of 18.22% / 19.34% and 7.75% / 8.11%. Some scanner
instructions are inlined into broader callers, so these are visible ancestry
measurements rather than complete instruction-level phase bounds. They also
include duties a successful treatment must retain. GLB32's visible string
ancestry is only 2.64% / 2.86%; no large fixed-case gain follows from this share.

Visible `Decoder::uint` ancestry is 2.88% / 2.94% for Unique256, about one
percent for GLB32 and Shared1024, and 0.11% / 0.19% for Object4096. The new
unknown-object numbers do not enter typed interpretation. Defer a general
integer rewrite: it cannot explain Object4096's residual, and its current
visible share is smaller than string scanning's. The older pre-projection
CPU percentages do not describe this accepted runtime.

Object4096 still has 71.17% / 71.44% in visible JSON ancestry. Its `consume`
self leaves occupy 18.03% / 17.30%, but only part belongs to strings; number,
container and other scanner callers also use it. `admission::admit` self
leaves include collapsed/inlined scanner work and cannot be labelled GLB
framing overhead. Private key SHA partitioning is absent. Remaining SHA
compression belongs to real source identity and must not be described as a
surviving private key digest.

The narrower shared-geometry cases retain separate costs. Visible format
source-profile ancestry is 15.70% / 15.65% for GLB32 and 18.74% / 18.40% for
Shared1024. Visible Core profile ancestry is 6.96% / 6.18% and 6.91% / 6.87%.
These groups include actual source relations and output writes; their total
is not removable overhead. A separate product/consumer audit will determine
which mandatory owner relations serve a real function, rather than reviving
the rejected per-owner sort and accessor-projection micro-optimizations.

## Mature parser comparison and selected experiment

Assimp 6.0.6 also constructs a RapidJSON DOM before typed glTF objects. Its
in-situ scanner decodes string values and interprets numeric values while
parsing; typed access reuses them. Its default member lookup is still linear.
Whole-document validation and duplicate-key behavior differ from Baozi's
contracts. This comparison establishes local repeated work, not a redundant
whole scanner, source map or typed-document phase. SIMD string scanning is
conditionally compiled; this investigation does not establish which SIMD
path the pinned binary uses.

The current byte-by-byte ASCII string branch repeats token-length arithmetic
and cursor/frontier maintenance. A bounded candidate can consume the existing
first byte, then advance an actual ordinary ASCII run within the current
admitted, physical-poll and token-cap endpoints. Quote, backslash, control and
non-ASCII keep their existing paths. Preserve DecodeWork totals, exact raw
ranges, UTF-8/escape validation, the early token cap and real cancellation.
This is distinct from the rejected 64-byte SHA-ingress treatment, which kept
the per-byte scanner. The candidate is not yet measured; ordinary paired runs
will decide retention. The entire visible string share is not removable time.

Complete stacks, per-leaf regions, overlapping service callers and source/
executable receipts use `post-lexical-gltf-cpu-*` under
`target/review/format-depth-execution/`. Eight summary rows are exported in
`2026-11-13-post-lexical-gltf-cpu.csv`. The accepted full 110-path result remains
57 paths above 1.2 times per round, with five separate RSS passes. The overall
latency goal remains open.

The diagnostic executable SHA-256 is
`7e959eb93ff919134243bb5ecde5deed2452ee7d0ca3aab3a0b15835a91d8d5d`.
