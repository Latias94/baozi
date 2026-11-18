# Keep the existing preparation handoff

The trial held `DirectEditOperation` in the caller and lent it to numerical
preparation, removing the outer owning `Result` from the preparation handoff.
It changed only `prepare.rs` on `58f54aa9`. All 52 focused nextest cases and
strict library Clippy passed. The tests covered startup failure with the
discovery prefix, cancellation, rollback and successful publication.

Two reversed 32-path comparisons passed the original semantic checks. They
found zero repeated changes beyond both IQRs and one microsecond. OBJ1
memory Prepare measured 28.0625 / 27.1665 µs on the reference and
29.3125 / 27.5000 µs on the trial. Assimp 6.0.6 measured
4.6045 / 4.5625 µs in the trial runs.

| OBJ1 Prepare diagnostic | Reference | Trial |
| --- | ---: | ---: |
| Instructions | 28,471 | 28,402 |
| Instructions at qualified `memcpy` callsites | 3,273 | 3,243 |
| Main-image code-page faults | 19 | 21 |

Both native intervals passed the original analytical and precision checks
with zero trace gaps. The `memcpy` attribution verified each main-image
parent's direct branch and indirect-symbol entry. The trial removes a Rust
value handoff and changes little in the emitted copy work. `execute_prepared`
still contains most of the copy instructions.

The single-file trial is withdrawn. The restored source matches all 1,069
frozen qualification inputs and 602 ordinary build inputs. Machine-local
`preparation-local-runtime-20261118-*` retains the patch, both collections,
binary hashes, checks and traces. The parent timing requirement stays open.
