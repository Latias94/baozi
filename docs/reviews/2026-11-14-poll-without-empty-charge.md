# Reject the empty parser poll charge deletion

The transition count audit found that `ParseContext::poll()` reached
`admit_service_work([])`. That path checks the service state, confirms the work
row is open, polls control and submits an empty attempted-work charge. A narrow
candidate retained the terminal preflight, callback reentry check, running/work
state checks and control/deadline poll, while omitting only the empty ledger
charge. Nonempty parser charges and all format/Core behavior stayed unchanged.

The candidate is rejected. Two complete 14-case memory-import rounds show zero
repeatable gains and zero repeatable regressions. The production source is
restored to `20ecc08ff3520b57d143ceda23919590bf173d4c`; no candidate code remains.

## Qualification

The candidate passed the relevant Rust 1.95 check and the combined Operation and
Import all-feature nextest run: **726/726 passed**. It used the same direct-list
consumer reference, the same 610 frozen source inputs, release O3, ThinLTO, one
codegen unit, System allocation, unwinding and Assimp 6.0.6 control. Each of the
14 memory-import lanes used three discarded fresh children and twenty retained
alternating pairs; round two reversed variant order. All semantic, precision and
source checks passed.

The candidate's absolute Baozi and same-round Assimp medians are in microseconds:

| Case | Baozi R1 | Assimp R1 | Baozi R2 | Assimp R2 |
| --- | ---: | ---: | ---: | ---: |
| STL1 | 91.875 | 15.812 | 85.334 | 14.625 |
| STL1024 | 102.542 | 36.895 | 113.166 | 38.334 |
| OBJ1 | 145.146 | 842.833 | 138.375 | 821.583 |
| OBJ16384 | 2,458.854 | 2,479.021 | 2,527.667 | 2,539.709 |
| Grid128 | 11,220.250 | 7,644.083 | 11,148.188 | 7,723.355 |
| GLB1 | 218.855 | 135.104 | 217.208 | 122.021 |
| GLB8 | 265.792 | 138.938 | 222.771 | 131.083 |
| GLB32 | 341.688 | 161.917 | 342.062 | 162.417 |
| OBJ grid2 | 149.708 | 795.041 | 155.708 | 793.021 |
| OBJ grid32 | 867.313 | 1,216.167 | 865.083 | 1,229.104 |
| PLY triangle1 | 102.333 | 124.625 | 112.104 | 136.688 |
| PLY points1024 | 129.708 | 215.958 | 123.604 | 223.812 |
| PLY F64 | 105.792 | 123.230 | 105.334 | 124.334 |
| OBJ1024 | 317.042 | 949.354 | 311.333 | 958.917 |

The candidate has 6 paths above 1.2x in each round and 1 path above 3x in each
round, the same counts as its reference. The complete rows, IQRs and deltas are
in [the paired CSV](2026-11-14-poll-without-empty-charge-lanes.csv).

## Decision

The empty admission is a plausible redundant operation in source terms, but
removing it does not move the endpoint. Keep the current poll boundary and its
existing ledger semantics. The corrected [transition audit](2026-11-14-transition-counts.md)
finds156 total control polls and only four empty parser admissions on STL1; the
earlier147 count omitted direct coordinator polls. Neither number is a removable-time budget. Do not continue
deleting individual safety checks from the common operation based on call counts.

The remaining root cause is split: small imports carry distributed fixed
construction and first-use executable work, while large OBJ/Grid and GLB inputs
carry real format and destination work. The next optimization must target one of
those actual format or construction regions with a separately measurable
responsibility.

Machine-local artifacts under `target/review/format-depth-execution/` include
`poll-without-empty-charge-candidate-build-manifest.json`, the ordinary summary,
four raw reports and the source patch. The executed nextest run is
`23aff27b-ef11-4959-91d6-0aeacb999b81`,726/726 passing; its output was returned in
the session rather than written to a separate verification log. The
candidate binary SHA-256 is
`8f058eac68347714e23bd6997c42a721d174b46c0878337490f7b539de5a4638`.
