# Reject coalesced OBJ record and first lexical-chunk admission

Reject the four-file candidate and restore the accepted source exactly. Combining
each OBJ/MTL record's Records admission with its first lexical DecodeWork chunk
removes one real control/account entry per record, but the two original affected
comparisons show zero repeatable gains and zero repeatable regressions. Counts and
the [current service samples](2026-11-14-current-residual-cpu.md) do not establish
that this single adjacent entry explains the complete OBJ residual.

The existing record scanner owns both admissions in the candidate. Their order is
Records then DecodeWork through the existing `charge_batch`; a denied record does
not attempt the lexical bytes. Empty records still count once, later lexical
chunks retain the original 4 KiB frontier, and token/numeric interpretation and
storage stay on the existing path. No common API, ledger/control implementation,
alternative parser, dependency or compatibility route is added.

All 198 OBJ nextest tests pass, as do strict all-target/all-feature OBJ Clippy and
formatting. The candidate's new two-limit regression checks Records-before-DecodeWork
rejection, exact attempted prefixes, zero tokens/vertices before denial and released
storage/no publication. Existing long-record, OBJ/MTL recovery and cancellation
checks pass. These checks qualify the rejected source, not a retained API or test.

Build at the same current absolute source path and Rust 1.95 O3/ThinLTO/one-codegen-unit/
System/unwind profile as the accepted whole-Scene-summary worker. Each of four
original memory paths retains twenty fresh engine pairs after three excluded
warmups; source-treatment order reverses in round two. All original analytic and
precision checks pass. Builds, tests and retained measurements do not overlap.

Microseconds; reference and candidate values are round one / round two:

| Original endpoint | Reference | Candidate | Candidate minus reference | Assimp in candidate run |
| --- | ---: | ---: | ---: | ---: |
| OBJ16384 import | 2595.500 / 2392.167 | 2394.271 / 2466.375 | -201.229 / +74.208 | 2333.437 / 2445.625 |
| OBJ16384 pipeline | 3583.542 / 3625.896 | 3634.042 / 3594.958 | +50.501 / -30.938 | 3352.709 / 3342.959 |
| Grid128 import | 11334.542 / 11144.626 | 11138.313 / 11285.292 | -196.230 / +140.666 | 7686.750 / 7670.250 |
| Grid128 pipeline | 11547.979 / 11477.417 | 11352.271 / 11394.354 | -195.709 / -83.063 | 8425.896 / 8537.438 |

None of the eight source-treatment differences exceeds both endpoint IQRs.
The [eight-row export](2026-11-14-obj-record-admission-lanes.csv) retains those IQRs,
all exact medians and contemporary Assimp controls. No broader matrix, package,
RSS or repeat-until-separated campaign follows this neutral result.

Reference SHA-256 is
`c11c147eec5cf74e37970af4d4daa7fb8a13b8fcbb117475bcb67768da3ed256`;
candidate SHA-256 is
`a2576ba19bdde5e1edc83891fef683d8b1af7d81143f3b4e93e32c88fc47a483`.
All four owned files, including the candidate-only test, match `6d46122` after
reversal; all 610 accepted release inputs match. The source patch, hashes, test
and build receipts, four raw comparison reports and explicit decision remain
under `target/review/format-depth-execution/obj-record-admission-*`.

Accepted runtime remains `4e7fa3c`. The next higher-priority question concerns the
small changed-normal preparation path that still exceeds the timing ceiling.
The earlier large-normal generation profile cannot locate that fixed small-task
cost: its OBJ1 generation and final-field envelopes were only about 11% and 5%
of that instrumented preparation. Confirm current complete first/subsequent-call
behavior before selecting another owner, numerical or accounting change.
