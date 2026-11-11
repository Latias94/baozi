# Reject the 16-unit ThinLTO profile

KTD40 is rejected. Changing only code generation from one to 16 units produces no
repeated ordinary gain and 29 repeated regressions across the existing 55 memory
lanes. All three owned isolated profile edits are restored, and all 1,666 accepted
input hashes match again. Main release profiles and runtime remain unchanged.
Accepted runtime is `ec1ab0e`; U9 and the goal remain incomplete.

## Scope and source identity

The candidate changes `codegen-units = 1` to `16` in the root, asset-consumer and
scene-consumer release profiles. Rust 1.95, opt-level 3, ThinLTO, System allocation
and unwind behavior remain fixed. It changes no source algorithm, dependency,
workload, clock, work accounting or prewarming.

Both workers are built from the same absolute source directory. Before and after
building, every frozen input matches its manifest; the candidate differs only in
those three profiles. Cargo's emitted executable is copied into a frozen worker.
The reference is the accepted control-extension-owner worker, SHA-256
`a34870381bd8b210b7451695f8ceb973bbd9deed1c099fe44da44a2ab7883eea`;
the candidate is
`00f323d7bcbaa35b20bffa5bb968b24302ef451caf60c7285bfc1b935179545f`.

Linked instructions increase from 5,607,052 to 6,793,320 bytes. Exception tables
increase from 168,404 to 263,744 bytes, and `__eh_frame` from 359,564 to 710,264
bytes. These are descriptive costs; the ordinary comparison decides retention.
An initial static-section export used the preceding reference. Its corrected
export uses the accepted worker; the ordinary collector used the correct reference
from the beginning.

## Ordinary comparison

Two complete 55-memory-lane A/B rounds use three discarded warmups and 20 retained
alternating Baozi/Assimp pairs per lane, reversing campaign order in round two.
Every retained child passes the maintained semantic, precision and copied-output
checks. No Cargo, tests, native profiler or other measurement runs concurrently.

The candidate has zero repeated gains and 29 repeated regressions beyond both
endpoint IQRs. Representative medians are microseconds:

| Case and stage | Reference R1 | Candidate R1 | Reference R2 | Candidate R2 |
| --- | ---: | ---: | ---: | ---: |
| STL1 prepare | 2.313 | 5.355 | 2.271 | 5.001 |
| grid128 prepare | 3.209 | 6.833 | 3.313 | 7.188 |
| grid128 import | 20,940.458 | 23,237.334 | 20,833.625 | 23,297.855 |
| grid128 extract | 934.688 | 1,227.604 | 936.104 | 1,217.146 |
| repeated OBJ16,384 import | 4,567.583 | 5,271.188 | 4,541.041 | 5,276.438 |
| GLB32 prepare | 3.708 | 6.396 | 3.646 | 6.417 |
| GLB32 import | 793.917 | 933.396 | 819.208 | 928.250 |

The [lane export](2026-11-11-thin-cgu16-lanes.csv) retains both medians, both IQRs
and the comparison decisions for every lane and round. Candidate Assimp ratios
exceed three in 26 memory lanes in each round. This subset does not replace the
accepted source's complete 110-lane qualification.

## Cleanup and continuation

All measured candidate hashes are checked before restoring the three owned files
from their verified baselines. The entire accepted 1,666-input manifest matches
afterward. Main was never modified. Build manifests, patch, frozen executable,
ordinary reports, summary and cleanup decision remain under
`target/review/format-depth-execution/thin-cgu16-*`.

The ordinary rejection ends this configuration experiment without repeating
workspace tests, archive rehearsal, full comparison or RSS qualification for a
losing profile. Keep the accepted ThinLTO profile with one codegen unit. Its latest
complete campaigns still have 41/41 timing breaches, all 41 repeated, and all five
selected same-method RSS checks pass. Continue by locating actual remaining work
before choosing another implementation.
