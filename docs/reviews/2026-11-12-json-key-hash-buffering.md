# Reject bounded ASCII SHA input spans

Batching plain JSON key input into at most64 borrowed ASCII bytes produces no repeated public
endpoint improvement. The candidate passes565 glTF tests, strict all-target/all-feature package
Clippy and workspace fmt. Two paired55-path fixed rounds and two paired8-path scaling rounds
have zero repeated gains and zero repeated regressions beyond both Baozi IQRs. Restore the exact
two owned scanner/control-test paths after verifying their frozen candidate hashes. Current
runtime remains `635b94a`; this candidate is not product code.

The attempted cut keeps SHA-256, decoded Unicode/escape bytes,32-byte partition digests and exact
duplicate-key equality. It consolidates SHA ingress using borrowed spans without another scan,
delimiter search, byte decoder, allocation, hash or policy backend. Each span stops before the
next actual admission/poll or raw-key limit; crossing bytes keep the original consume/hash order.
The real hasher is drained before escapes/non-ASCII/close/error dispatch. Tests observe actual
hash updates and poll cursors, preserving both original UTF-8 frontiers. Additional cases cover
ASCII post-frontier cancellation,63/64/65-byte mixed escape equivalence and a128KiB key that
must stop at its8-byte raw limit before a late invalid UTF-8 suffix. No synthetic hash progress
or extra WorkUnits transcript is introduced.

## Ordinary measurements

Reference is dense-extraction binary `0df479...`; candidate uses the same absolute isolated
source path, Rust1.95.0/O3/ThinLTO/one-codegen-unit/System/unwind and pinned Assimp6.0.6.
The builder verifies candidate inputs and restores all1,666 isolated baseline inputs. Each
engine/path runs20 retained fresh children and three excluded warmups, reversing variant order
in round two. All original complete output/precision checks succeed, with no concurrent build,
test or sampling. The [126-row paired export](2026-11-12-json-key-hash-buffering-lanes.csv)
retains all medians, deltas, IQRs and ratios. Import microseconds:

| Input | Before R1/R2 | Candidate R1/R2 | Candidate Assimp R1/R2 |
| --- | ---: | ---: | ---: |
|GLB32|502.688/505.521|481.229/517.667|152.833/163.458|
|Shared1024|5750.292/5754.208|5750.979/5758.375|733.480/735.875|
|Unique256|4829.562/4886.167|4792.917/4834.604|1162.688/1139.250|

No targeted gain exceeds both endpoint IQRs twice. Fixed candidate paths above1.2x number31/30;
all eight scaling paths remain above1.2x. Source-derived SHA ingress reductions are not hashing
or scanner speedups. Same compression/padding, per-byte scanner enforcement, structural rows,
duplicate sorting and typed decoding remain. Do not retain this mechanism just because it uses
fewer updates, or reinterpret its nominal Unique256 result as a confirmed improvement.

Continue the larger representation question: the scanner already classifies member names for
source mapping while typed lookup repeatedly decodes the stored raw keys. A bounded audit will
decide whether one native key representation can remove repeated work without another directory,
hash/cache layer or parser framework. Separately audit the necessity of generic containment around
closed Core writers; prior rejected storage-session/concrete-execution changes stay rejected.
Neither audit has an implementation or speed result yet.

The [last complete current comparison](2026-11-12-native-dense-extraction.md) still has60 paths
above1.2x per round, with five RSS passes. The goal remains open. No new complete110/RSS claim,
package, push or PR belongs to this rejected implementation.

Receipts and the complete rejected patch use `json-key-hash-buffering-*` under
`target/review/format-depth-execution/`. Candidate SHA-256:
`3c4a243cf84d857fcc8d1ede0e456165c40e7811cc434d310bc13336b96af908`.
