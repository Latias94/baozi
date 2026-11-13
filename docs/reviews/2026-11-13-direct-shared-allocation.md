# Store a shared allocation without an outer absent state

`SharedRetainedStorage<T>` now owns its mandatory allocation directly. Its inner final-owner
wrapper already performs the complete cleanup, so the outer allocation Option, custom Drop and
three sole cleanup adapters are removed. This is a common storage implementation change, with
no format, consumer, public signature, extra protocol or dependency change.

Two complete reversed-order 110-path comparisons show **zero repeated gains and zero repeated
regressions** beyond both variants' IQRs. The same seventeen paths exceed three times Assimp in
both rounds. Keep this deletion of unnecessary state without claiming a loading speedup. The
ordinary executable decreases from 6,152,576 to 6,054,416 bytes, by 98,160 bytes; this is file size,
not a measurement of resident code, heap saving or removable protocol time.

## One actual destruction mechanism

Both construction sites always supplied the outer allocation. Only the old outer Drop took it;
there was no valid missing-allocation state available to a living owner. Reads, account membership
and sharing now access the direct field. Allocation stays declared before optional operation
attribution so its cleanup completes first.

Previously, outer Drop called `RetainedAllocation::release_storage`, then the specialized
`FinalOwnerAllocation::release`, then `into_unique_inner`. It selected the final owner atomically,
extracted the inner with `UniqueArc::into_inner`, released the payload and physical lease, and
finally let the outer attribution end. The existing generic final-owner Drop performs that same
selection and extraction, calling the same `RetainedFinalOwnerInner::release_retained` body.
Using that existing Drop removes the duplicate entry rather than inventing another owner.

The shared header is freed during extraction, before payload destruction and physical refund.
A plain Arc destructor would refund while the header allocation still exists. Keep the inner
taken/unarmed states, fallible allocation, arming, generic final-owner Drop and lease guard.
Inline storage cleanup, actual header formula, one physical charge, strong/weak attribution,
account lineage, poison handling and immutable cross-generation sharing remain on their original
paths. No output, numeric check or actual work action is omitted or replaced by a fabricated one.

## Actual qualification

The three production files remain byte-identical through qualification and collection. All
258 Operation tests pass, including concurrent final-owner selection, both typed drop orders,
cross-thread host unwind, exact capacity/headroom, payload-before-refund, poison/rollback and
original ledger/account lifetime checks. No new layout mirror or implementation-shaped test is
introduced, and no production correction is required after the first compile/test run.

The complete workspace passes 2,870 tests with six existing manual skips. Strict all-target/all-feature
workspace Clippy on Rust 1.95 passes. The assets consumer passes 145 tests with its one existing
manual scale skip, and the independent Scene consumer passes nine, including the real external
format. Stable Rust 1.100 library Clippy and its nine Scene cases pass; workspace formatting passes.

The fuzz library first passes nine and fails seven because its exact work-vocabulary assertion
was missed by the preceding v20 metadata migration. The separate `7a484e4` follow-up corrects that
literal and the two current guide labels. All sixteen fuzz tests, strict all-target/all-feature
fuzz Clippy and formatting then pass. The failed run is retained; no numeric/control assertion is
weakened. This is not a shared-owner regression. No new complete doctest, archive or sanitizer
campaign is claimed for this small private-owner cut.

## Ordinary observations

Reference is the qualified final normal v20 executable, SHA-256
`32423c223480883fbea95ec1c1d24fc0db5cc31d50aecacfcf123eb3463a7928`.
The shared-owner candidate is
`30ececded6ca83443c5fd501d978d6fefc30f8863de3250cd137029d3360a35f`.
Both use the same main source path, Rust 1.95, O3, ThinLTO, one codegen unit, System allocation
and unwind. There is no instrumentation, priming, moved clock or omitted output. The treatment
is the three actual Operation files; the accompanying metadata correction does not change any
ordinary runtime input. All 610 recorded release inputs are checked before and after the build
and collections.

Each round uses the original fourteen cases and all 110 paths, retaining twenty fresh children
per engine/path after three excluded warmups. Variant order reverses in round two. All original
analytic and precision observations pass. The pinned Assimp 6.0.6 source and separate F64 PLY
control remain unchanged. Cargo, tests, profilers and other collectors do not overlap sampling.

The [220 paired observations](2026-11-13-direct-shared-allocation-lanes.csv) contain every absolute
median, both IQRs, delta and contemporary Assimp value. Selected memory-path values below are
microseconds, round one / round two:

| Endpoint | Reference Baozi | Candidate Baozi | Candidate IQR | Contemporary Assimp |
| --- | ---: | ---: | ---: | ---: |
| STL1 import | 84.500 / 91.042 | 95.125 / 92.312 | 31.218 / 30.864 | 16.334 / 14.958 |
| STL1024 import | 123.270 / 128.145 | 132.792 / 127.687 | 40.729 / 19.698 | 37.250 / 39.688 |
| OBJ1 prepare | 50.604 / 49.916 | 47.792 / 47.625 | 12.865 / 9.999 | 5.312 / 5.312 |
| OBJ16384 prepare | 1,211.042 / 1,190.022 | 1,184.626 / 1,198.251 | 74.563 / 42.521 | 522.291 / 528.188 |
| GLB32 extract | 9.541 / 10.041 | 9.104 / 8.624 | 1.270 / 1.073 | 5.854 / 5.250 |

No selected or unlisted lane separates in the same direction beyond both IQRs in both rounds.
Ratios exceed 1.2 on 56 / 54 paths, with 53 repeated; ratios exceed three on 17 / 17, all repeated.
Neither the original timing ceiling nor the 1.2 aspiration is achieved.

Five separate whole-child Darwin pipeline/memory observations use three fresh children per engine
and zero warmups, including setup, final output and destruction:

| Input | Baozi median bytes | Assimp median bytes | Ratio |
| --- | ---: | ---: | ---: |
| obj-repeated-16384 | 16,089,088 | 26,853,376 | 0.5991 |
| obj-grid-128 | 25,214,976 | 38,043,648 | 0.6628 |
| gltf-shared-32 | 5,226,496 | 3,047,424 | 1.7151 |
| ply-f64-neighbors | 4,046,848 | 4,472,832 | 0.9048 |
| stl-repeated-1024 | 4,308,992 | 2,818,048 | 1.5291 |

All five medians remain below three times Assimp. These are actual final-binary process peaks,
not a paired heap or resident-memory saving claim.

Machine-local `direct-shared-allocation-*` artifacts under `target/review/format-depth-execution/`
retain source inputs, build identity, all qualification attempts, four ordinary collector reports
and the separate RSS report. The initial necessity read and isolated draft remain under
`.git/baozi-review/format-depth-execution/`. Next, price actual normal generation versus final
checked-field retention before considering a larger ownership transfer. A separate common
base-pose query draft removes identity-prefill and the unreachable finite-F32 local-output check;
it is not part of this measured source and still needs execution and ordinary comparison.
