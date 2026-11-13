# Locate actual complete primary snapshot hashing

Complete primary SHA-256 takes **640.208 / 638.270 μs** on Grid128, about **5.52% / 5.42%** of the same-child instrumented import. Unique256 takes **48.395 / 47.834 μs**, about1.9%; STL1 takes **0.959 / 0.709 μs**, below1%. Hashing is a concrete additional responsibility compared with Assimp, but cannot explain the whole remaining gap, especially small STL and glTF.

Accepted runtime is `99442ee541df5208d7ee434ed65edcd4022552a6`; report-only HEAD at build is `f507478`. One isolated source overlay adds exactly two Instant reads around the existing `bind_primary` call to `chunked_sha256`, followed by one stderr record after the span. The original hash, complete bytes, work admission, chunk polling, digest publication and failure propagation remain unchanged. No per-chunk clock, prewarming, omitted service or production hash change is included.

Three original inputs each run20 retained fresh children after three excluded warmups, twice with reversed case order. All **138 imports pass the original analytic geometry and scalar-precision checks**. [Every child](2026-11-13-primary-hash-span.csv) retains input length, public import and actual hash spans, per-child fraction and raw output references. These are diagnostic clocks, not ordinary endpoint improvements. Do not subtract these medians from another binary's latency or assume the entire span is removable.

| Input | Input bytes | Instrumented import μs R1 / R2 | Complete hash μs R1 / R2 | Per-child fraction median R1 / R2 |
| --- | ---: | ---: | ---: | ---: |
| obj-grid-128 | 1830715 | 11615.146 / 11820.396 | 640.208 / 638.270 | 5.525% / 5.419% |
| gltf-dependency-unique-256 | 138448 | 2577.021 / 2549.771 | 48.395 / 47.834 | 1.930% / 1.911% |
| stl-repeated-1 | 134 | 108.312 / 91.479 | 0.959 / 0.709 | 0.833% / 0.788% |

Current source hashes each primary snapshot once and reuses its digest; acquired dependencies cache complete digests in their actual immutable snapshot owners. This observation establishes no duplicate full-source hashing. The digest serves resource observations and authoring resource identity/fallback machinery, so default removal or explicit opt-in requires a real consumer/identity decision rather than deleting the call. A separate bounded necessity read is examining those consumers. No optional-hash API or fabricated digest is implemented here.

Rust1.95/O3/ThinLTO/one codegen unit/System/unwind, the identical absolute isolated source path and existing original collector validation are retained. Binary SHA-256 is `58977329fc16e77332e595c4c2af72e513c6d37bd0d577f70ff48c34d892d1a4`. Local `primary-hash-span-*` preserves the exact overlay, source/build hashes, receipt and raw observations. The original isolated baseline is restored and hash-verified. Build, tests, samplers and collection never overlap. The measurement precedes the new private glTF streamed-declaration implementation; its results describe accepted source, not that unfinished replacement.

Continue the measured larger glTF syntax/type-construction replacement while the hash necessity decision remains separate. Latest accepted ordinary qualification stays [direct declaration sources](2026-11-13-direct-declaration-sources.md):57/56 full paths above1.2,55 repeated, five RSS passes. No new endpoint qualification or completed1.2 goal is claimed.
