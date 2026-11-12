# Reject moving owner defaults into the final profile writer

The complete Core/Import candidate passes correctness qualification but earns no
stable ordinary latency improvement. Reject it and restore the accepted `b7aa582`
runtime exactly. No owner-default API, new default-reference error or second
completion path remains in production. The 1.2-times latency goal remains open.

The current diagnostic puts STL1 profile construction around 8.75 / 8.90 us and
submission outside Core around 8 us. Source inspection identifies a redundant
job: Import copies and sorts explicit owner provenance, then manufactures a
complete authoring table that Core reads into its final dense table. This is a
concrete deletion opportunity, not a prediction that those full spans disappear.

The candidate removes both Import temporary owner vectors, the sort/merge,
seventeen constructor function pointers and their helper. A borrowed document
and resource-default pair reaches the one existing Core writer. It validates
explicit rows first, then fills only unoccupied final owner slots. Image defaults
use the actual appearance resource IDs; explicit owners retain priority. Source
identity creation, resource snapshots, the guard against appended IDs masking a
bad producer reference, original control/ledger authority and final publication
are retained. The singleton compiler and empty-domain representations are absent.

Qualification passes **2,941 workspace tests**, six existing skips, **30 doctests**,
strict all-target/all-feature workspace Clippy and formatting. New checks cover
all owner domains, actual image-resource mapping, explicit priority, invalid
unused default IDs and resource order, preallocation capacity/work limits,
partial-default cancellation and released storage. Import checks exercise
producer defaults through actual snapshot completion. These results qualify the
rejected candidate's behavior; they are not new tests retained in accepted source.

Build at the established absolute isolated source path with Rust 1.95.0, O3,
ThinLTO, one codegen unit, System allocation and unwind. Compare against the
accepted line-window binary. Each lane retains twenty fresh children after three
excluded warmups. Round two reverses reference/candidate order. All original
semantic and precision validations pass. Cargo, tests, samples and collectors run
serially. A stable change must exceed both endpoint IQRs in both rounds.

Selected import medians in microseconds; delta is candidate minus reference.
Assimp 6.0.6 is separately measured in the candidate round.

| Memory endpoint | Round | Before | Candidate | Delta | Assimp | Candidate / Assimp |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| STL1 | 1 | 104.625 | 100.645 | -3.979 | 16.355 | 6.154 |
| STL1 | 2 | 102.708 | 102.416 | -0.291 | 15.208 | 6.734 |
| STL1024 | 1 | 166.417 | 158.042 | -8.375 | 39.812 | 3.970 |
| STL1024 | 2 | 161.333 | 158.958 | -2.376 | 39.416 | 4.033 |
| GLB32 | 1 | 446.292 | 440.041 | -6.250 | 155.896 | 2.823 |
| GLB32 | 2 | 485.916 | 418.354 | -67.562 | 156.271 | 2.677 |
| Grid128 | 1 | 12,109.771 | 12,021.125 | -88.646 | 7,722.542 | 1.557 |
| Grid128 | 2 | 11,964.646 | 11,867.354 | -97.291 | 7,693.271 | 1.543 |
| Unique256 dependency GLB | 1 | 4,302.833 | 4,241.042 | -61.792 | 1,210.604 | 3.503 |
| Unique256 dependency GLB | 2 | 4,347.083 | 4,287.479 | -59.604 | 1,237.979 | 3.463 |

Across two 55-path fixed comparisons and two eight-path dependency comparisons,
there are **zero stable gains and zero stable regressions**. Several medians move
downward, but their deltas do not separate from both distributions twice. The
smallest STL deltas are particularly small relative to its remaining roughly
85-us gap. Do not interpret the full profile span as removable duplicate work or
keep the added public metadata and validation on an expected future speedup.

The [126 paired rows](2026-11-13-profile-owner-defaults-lanes.csv) retain absolute
values, deltas, both IQRs and Assimp ratios. Candidate executable SHA-256 is
`93190dc5dc6d4ee95de7bf6518ef91eda902dac7df7c8a2ac374e7c2d6e918d7`.
Artifacts under `target/review/format-depth-execution/profile-owner-defaults-*`
retain the exact fourteen-file treatment, full build inputs, normal binary,
checks, observations, decision and hash-verified owned-path restoration. The
isolated builder also restores only its established baseline copy.

No full 110-path or RSS campaign runs on this rejected candidate. Accepted
runtime remains `b7aa582`, with its previous complete qualification. Next test
the independently frozen exact-singleton compiler, then the separately justified
empty deformation/animation owner deletion. Keep investigating actual work if
these do not earn an ordinary improvement; do not reopen executor-layout or
unchanged work-transcript variants.
