# Rejected glTF temporary attribute-descriptor pooling

Reject this candidate: both complete 55-path fixed-memory rounds and both eight-path dependency rounds show **zero repeated gains and zero repeated regressions**. The first four-path comparison also has no repeated gain. Removing temporary allocation requests did not establish an endpoint benefit above both IQRs in both rounds. Keep the existing per-primitive descriptor vectors.

The reference is commit `217c5a1008ed2dde91d55c24c8ce62807ddea8ee`, ordinary binary `16556f15415e8b0a1fda2b4bbc801455979933e786b4ce684a9f0fc65d9ae2d1`. The rejected binary is `637a4b7f8e2b7ebae0a4e98c1635a3dc9b9470f1cfe795f2469ce6e937cdad75`. Assimp remains 6.0.6 at `a79ff6bbce54d3e01186a918dc6374ed55317426`.

The five private glTF files moved temporary attribute descriptors into one geometry-owned admitted vector, with per-primitive ranges. The previously accepted F32/U32 value pools remained. Existing selected preflight counted actual descriptors, excluding influences; final submission converted the descriptor collection in one traversal and retained original accessor origins. The source-derived Shared1024 reduction of 1,023 vector allocation requests was not a measured allocation count or a speedup forecast. Aggregate reservation changed actual admission timing; no fake work or capacity padding was introduced.

[All 126 paired observations](2026-11-13-gltf-flat-descriptors-lanes.csv) retain medians, IQRs, differences and Assimp ratios. Representative memory-import rows are:

| Case | Before μs R1 / R2 | Candidate μs R1 / R2 | Candidate − before μs R1 / R2 | Assimp μs R1 / R2 | Candidate / Assimp R1 / R2 |
| --- | ---: | ---: | ---: | ---: | ---: |
| gltf-shared-32 | 375.416 / 372.396 | 310.062 / 376.438 | -65.354 / 4.042 | 144.417 / 162.833 | 2.147 / 2.312 |
| gltf-dependency-shared-1024 | 3755.562 / 3771.146 | 3566.813 / 3695.229 | -188.750 / -75.916 | 772.062 / 801.270 | 4.620 / 4.612 |
| gltf-dependency-unique-256 | 3354.438 / 3374.354 | 3332.625 / 3398.771 | -21.812 / 24.416 | 1227.312 / 1216.667 | 2.715 / 2.794 |

The candidate passes all-target/all-feature glTF check, all **529** glTF tests, strict affected Clippy, **145** assets tests with one existing skip, **16** fuzz library tests and formatting. A bounded static five-file review finds zero substantiated P1/P2 issues. Those passes establish correctness checks for the candidate, not a performance gain.

The normal comparison retains the identical source path, Rust 1.95 O3/ThinLTO/one codegen unit/System/unwind profile, public stage clocks, precision and analytic geometry checks. Each lane retains 20 fresh children after three excluded warmups; the variant order reverses in round two. Repeated changes must exceed both IQRs in both rounds. Builds, tests and collections run serially.

All five live candidate files were checked against their frozen hashes before restoring their original HEAD bytes, then checked against the original application hashes. The restoration changes no other source and retains the negative measurements. No new full 110-path or RSS campaign was run for this rejected candidate. The accepted 217c5a1 results remain the latest complete qualification.

The latency target remains Baozi/Assimp at most 1.2. Continue with the separately located `JsonScanner::consume` call boundary and the newly audited consumer-free raw JSON descendant index rows; do not infer that fewer allocation requests alone solve the remaining gap.
