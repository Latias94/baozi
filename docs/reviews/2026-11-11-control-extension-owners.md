# Put implicit cleanup with actual control extension owners

KTD35 is retained as `ec1ab0e`. Optional cancellation and observer owners now contain their
own implicit destructor panics. Explicit operation completion still records the original first
failure and independently attempts both drops. The empty outer control needs no custom Drop.
Seven unchanged preparation lanes improve beyond both endpoint IQRs in two ordinary same-path
comparisons, with no repeated affected regression. The complete 3x timing target remains open.

## What changed

One private `OwnedExtension<T>` in `control.rs` owns the original optional Arc or Box. Consuming
explicit disposal takes the real owner and returns the existing containment result. Implicit
field destruction takes and contains the same owner without manufacturing terminal evidence.
Both extension owners are detached before explicit disposal; cancellation still precedes observer,
and the original sticky failure remains authoritative. Replacement, callback panic, opaque panic
payload handling, signal-method panic and final cancellation preserve their previous boundaries.

The coordinator changes only the borrow used to clone the original cancellation Arc. Progress
delivery moves the original observer Box out and back through its existing catch boundary. No
public API, allocation, unsafe code, absence fast path, global priority rule, ledger/work contract,
format behavior or output representation changes. The old whole-control custom Drop is deleted.

Under the accepted ThinLTO build, the default no-effect preparation route no longer executes its
former unconditional outer drop call. Real extension disposal remains conditional on presence;
the remaining aggregate drop call belongs to an error/unwind route. The caller grows from
20,484 to 21,344 bytes and total instructions from 5,604,972 to 5,607,052. Thus static code
size is a cost, not the retention criterion. The earlier one-inline-attribute candidate produced
a byte-identical binary and was rejected before tests/timing; its body is not included here.

## Ordinary same-path result

Both frozen workers use the same absolute source directory, Rust 1.95, opt-level 3, ThinLTO,
one codegen unit, System and unwind behavior. Exactly two Operation source files differ from
the `ae389ea` reference; all 1,666 input hashes are checked before and after building. Two
55-memory-lane rounds cover the complete 14-case corpus with three discarded warmups and
20 alternating Baozi/Assimp pairs per lane. Campaign order reverses in round two. Every child
passes the maintained semantic, precision and copied-output checks. No Cargo, tests, profiler
or second measurement runs concurrently.

All seven repeated gains are unchanged preparation. Values are median microseconds (IQR):

| Case | Reference R1 | Candidate R1 | Reference R2 | Candidate R2 |
| --- | ---: | ---: | ---: | ---: |
| grid2 | 3.625 (1.073) | 2.521 (0.530) | 3.708 (0.709) | 2.479 (0.614) |
| grid32 | 3.542 (0.854) | 2.583 (0.343) | 3.771 (0.667) | 2.562 (0.500) |
| grid128 | 4.292 (0.323) | 3.000 (0.375) | 4.333 (0.312) | 3.042 (0.188) |
| STL1 | 3.500 (0.604) | 2.333 (0.469) | 3.646 (0.458) | 2.291 (0.656) |
| STL1024 | 3.541 (0.459) | 2.500 (0.469) | 3.751 (0.750) | 2.396 (0.593) |
| triangle PLY | 3.812 (1.083) | 2.438 (0.593) | 3.583 (0.854) | 2.375 (0.584) |
| F64-neighbor PLY | 3.646 (0.864) | 2.333 (0.479) | 3.792 (1.052) | 2.604 (0.396) |

No lane has a repeated regression beyond both endpoint IQRs. Import, changed preparation and
pipeline have no repeatable gain on this evidence. Small GLB preparation moves down without
passing the repeat criterion. These results qualify the targeted preparation work only.

## Behavior, public consumers and packages

The three focused Operation/postprocess/Import all-feature suites pass 1,863 tests with two
existing skips. Strict all-target/all-feature Clippy for those packages passes. Independent
correctness review finds no defects, residual correctness risks or testing gaps. Existing tests
exercise independent destructor panics, replacement first cause, implicit drop, opaque payloads,
callback/method panic, original semantic rejection and both real Validate cancellation boundaries.
No mirror tests are added for an unchanged contract.

After exact integration into main, workspace nextest passes 3,679 tests with six existing skips,
all 78 doctests pass, strict workspace Clippy and fmt pass, asset-consumer nextest passes
142 with its existing skip, and scene-consumer nextest passes nine with the explicit all-format
expectation. Offline package rehearsal passes ten archives, 12 consumer configurations and
eight independent format tests. Both changed Operation sources extracted from the actual archive
match the measured source hashes. A receipt-name collision stopped the first integrated wrapper
before Cargo; the corrected run uses a distinct integrated receipt and retains the focused one.

## Complete timing and memory checkpoint

Both final 110-lane rounds pass all semantics. Each has 41 ratios above 3x, with the same
41 repeated identities as `ae389ea`: eight import, 18 prepare, ten extract and five pipeline.
The absolute gate therefore remains incomplete despite the targeted improvement. The
[complete export](2026-11-11-control-extension-owner-lanes.csv) retains each engine's medians
and IQRs. It is not replaced by the affected 55-lane comparison.

The five prescribed Darwin `/usr/bin/time -l` whole-child RSS cases all pass. These three-pair
memory observations are separate from ordinary timing:

| Case | Baozi median bytes | Assimp median bytes | Ratio |
| --- | ---: | ---: | ---: |
| OBJ16,384 | 18,677,760 | 26,836,992 | 0.696 |
| grid128 | 31,162,368 | 38,010,880 | 0.820 |
| GLB32 | 6,668,288 | 2,949,120 | 2.261 |
| F64-neighbor PLY | 5,079,040 | 4,407,296 | 1.152 |
| STL1024 | 5,357,568 | 2,752,512 | 1.946 |

A contemporaneous reference gives differences of +81,920 / −475,136 / −16,384 / +32,768 /
+32,768 bytes in that order. Both OBJ differences are within roughly 1 MB endpoint IQRs.
The PLY/STL increases are two 16 KiB pages. Native `heap` and `vmmap` inspect both original
frozen workers held only at final stdout, after real Scene/report drop; draining the response
then passes the original semantic validator. Their live heap size distributions, malloc
resident/dirty storage and 176 KiB dirty stack match exactly. Candidate `__TEXT` residency is
32/48 KiB higher in those held PLY/STL snapshots. No heap growth is observed there; the small
code-page occupancy remains a stated cost, not a claimed memory improvement. These held native
snapshots cannot replace the original peak RSS values or prove the exact instant of its peak.

Reference binary SHA-256 is
`b5c358b19aea1163bc46493ad78617e098620e2dc2329924ff6b4e86f3920e3d`; candidate is
`a34870381bd8b210b7451695f8ceb973bbd9deed1c099fe44da44a2ab7883eea`.
The exact two-file patch, build/source manifests, static witness, focused/integrated checks,
ordinary A/B, final full matrix, contemporaneous RSS and native observations remain under
`target/review/format-depth-execution/control-extension-owner-*`. Worker/reviewer reports remain
in `.git/baozi-review/format-depth-execution/`. Both agents are closed. U9 and the active goal
remain open; the actual control-owner fix does not close the much larger import gap.
