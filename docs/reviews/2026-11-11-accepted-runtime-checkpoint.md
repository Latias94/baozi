# Accepted runtime: complete timing, RSS and archive checkpoint

The accepted `abb3878` runtime passes all semantic lanes, the five selected same-method RSS
comparisons and the current archive-consumer rehearsal. Timing remains incomplete: exactly the
same 43 of 110 lanes exceed 3x in each of two ordinary rounds. The goal remains active; this is
a current-source checkpoint, not performance completion or release authorization.

KTD16 was [qualified and withdrawn](2026-11-11-selected-validation-inheritance-experiment.md)
before this measurement. Documentation HEAD was `3cd4027`; all production source still matches
`abb387816309d4c714e5bccc88c90f075b2ab977`. No v9 contract or inherited-validation candidate is
included in these observations.

## Complete ordinary timing

Fourteen cases and all 110 admitted file/memory import, preparation, extraction and pipeline
lanes ran in both rounds. Each lane used three discarded fresh warmups and 20 retained fresh
alternating Baozi/Assimp pairs. All retained pairs succeeded semantically. No Cargo, test,
profiler or other measurement ran concurrently.

The saved ordinary Baozi executable SHA-256 is
`f2d16814e4730541308e5e129a50fc62889649e94b9725ea39d8dc09485fc451`.
Its retained build manifest binds the actual Cargo artifact, full source inputs and 505 compiled
workspace inputs. Builds use Rust 1.95 release, ThinLTO, one codegen unit and System allocation.
Both Assimp controls remain version 6.0.6 at
`a79ff6bbce54d3e01186a918dc6374ed55317426`, with separate F32/F64 builds. The corpus, digests,
widths, selected fields, normal policies and endpoints follow the
[maintained protocol](../testing/assimp-comparison.md).

| Stage | Round 1 lanes above 3x | Round 2 lanes above 3x |
| --- | ---: | ---: |
| Import | 8 | 8 |
| Preparation | 18 | 18 |
| Extraction | 10 | 10 |
| Pipeline | 7 | 7 |
| Total | 43 | 43 |

All 43 failing lane identities repeat. The [complete lane export](2026-11-11-accepted-runtime-lanes.csv)
retains both medians and IQRs, including every passing lane. Representative memory-mode medians
below are microseconds; the last column divides the two engine medians separately for each round.

| Workload / stage | Baozi, rounds 1 / 2 | Assimp, rounds 1 / 2 | Ratio, rounds 1 / 2 |
| --- | ---: | ---: | ---: |
| One-triangle STL / import | 237.833 / 253.479 | 18.438 / 16.708 | 12.90 / 15.17 |
| GLB32 / pipeline | 974.979 / 982.687 | 172.396 / 178.146 | 5.66 / 5.52 |
| OBJ grid128 / import | 21,051.458 / 21,084.521 | 8,091.938 / 8,081.208 | 2.60 / 2.61 |
| OBJ repeated 16,384 / prepare | 1,463.375 / 1,478.416 | 559.334 / 545.146 | 2.62 / 2.71 |
| One-face OBJ / prepare | 150.480 / 149.375 | 5.625 / 5.625 | 26.75 / 26.56 |
| One-triangle STL / unchanged prepare | 2.646 / 2.625 | 0.416 / 0.417 | 6.36 / 6.30 |
| One-triangle STL / extract | 2.980 / 2.750 | 0.667 / 0.667 | 4.47 / 4.12 |

Tiny timer resolution and dispersion remain visible in the raw reports and export. The table
does not assign a complete root cause or claim that any failed experiment improved these lanes.
Large grid import and large repeated-OBJ preparation pass this checkpoint; remaining costs span
the shared runtime, changed/unchanged preparation and public extraction.

## Same-method whole-child memory

A separate collection ran the five selected memory-mode pipeline cases, with zero warmups and
three retained pairs each. Both engines use `/usr/bin/time -l`; `maximum resident set size` is
recorded in bytes. All cases passed semantics, with `rss_method: darwin-time-l`,
`measurement_mode: darwin-memory` and `timing_eligible: false`. These are whole-child peaks,
including setup, verification and serialization, not stage peaks or ledger estimates.

| Case | Baozi median bytes | Assimp median bytes | Ratio |
| --- | ---: | ---: | ---: |
| OBJ repeated 16,384 | 15,958,016 | 26,836,992 | 0.595 |
| OBJ grid128 | 31,653,888 | 37,994,496 | 0.833 |
| GLB32 | 6,701,056 | 2,932,736 | 2.285 |
| F64-neighbor PLY | 5,079,040 | 4,407,296 | 1.152 |
| STL repeated 1,024 | 5,390,336 | 2,736,128 | 1.970 |

All five meet the current 3x memory checkpoint. Another accepted runtime change still requires
source-matched final measurements; these observations cannot qualify a later binary.

## Actual package artifacts

`python3 scripts/check_packages.py --toolchain 1.95.0 --offline` generated and extracted the ten
maintained `.crate` archives. A fresh directory-source rehearsal built and ran all 12 fixed
application configurations. The same independent format/app source then passed all eight tests
against those archive dependencies, covering real input-driven F64/Corner data, option authority,
nested dependencies, typed failure, cancellation and owned output lifetime. No product dependency
used a checkout path or substitute patch.

All 754 ordinary archive files match the current checkout byte for byte. Thirty Cargo-generated
manifest/original-manifest/VCS files were identified separately; the script verifies the normalized
package identities and exact extracted source roots. All 1,651 frozen checkout inputs remained
unchanged through the rehearsal. No archive was published.

Machine-local staging remains at `target/package-check-q8qdl2ra`. Its archives, registry directory
source, staged applications and fresh build outputs are retained. This closes the archive gate for
the present accepted source, while later production changes require a matching rehearsal.

## Evidence and next work

`target/review/format-depth-execution/accepted-abb3878-current-decision.json` owns the two full
ordinary round summaries and five RSS comparisons. Adjacent `accepted-abb3878-current-*`
directories preserve all reports and raw child records. The package log, source hashes, archive
hashes and receipt use the `accepted-abb3878-package-*` prefix.

The next decision is whether actual shared execution code can be made smaller without changing
failure owners, control debt, public precision or physical-account eligibility. Its feasibility
requires linked-code and lifetime evidence. A smaller source representation, another isolated
validation shortcut or a moved benchmark boundary is not a performance result. Continue U9
within the existing four-format scope; do not mark the goal complete while these 43 lanes fail.
