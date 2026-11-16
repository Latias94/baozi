# One Appearance factory under the pending Scene

Appearance rows and payloads now use one `build_inline` factory under their
existing pending output root. Admit the five row capacities and two payload
capacities together, execute the same row writers before the same payload
writers, and reconcile their checked sum of actual backing bytes. No separate
owner, public interface, compatibility path or execution framework is added.
This is a shared Core change; the format parsers are unchanged.

The [preceding geometry simplification](2026-11-17-geometry-one-envelope.md)
removed another nested factory without establishing a latency gain. The same
source review identified this complete Appearance cut. It did not select a
whole Profile merge: metadata materialization there precedes real controlled
sorting, owner normalization and failure diagnostics.

## Admission, errors and ownership

The old row factory admitted and completed its work before the payload factory
admitted work, text bytes and capacity. The combined factory checks the sum of
both work forecasts, the original semantic-byte amount and all seven capacities
before the first row allocation. Preserve checked arithmetic and actual
returned backing sizes rather than treating the capacity envelope as final
allocation size.

This deliberately changes internal denial order. A payload budget can reject
before an invalid row is visited, and the attempted/consumed prefix can differ.
The combined capacity envelope can also reject sooner than two sequential
envelopes with an intervening shrink. Equal final backing sizes do not establish
equal peak admission across every allocator layout. These are pre-release
breaking changes; they do not change the global Requested/first-trusted
terminal-cause precedence.

Actual row and payload actions, finite/source/semantic checks and bounded
cancellation stay in their original writers. A payload rejection drops completed
rows and partial payload buffers inside the same pending root. No local writer
claims DraftBuilt, validation or publication. Real Validate/DraftBuilt boundaries
and failed-edit preservation remain unchanged.

Four new retained-executor tests cover combined exact/one-short work, text and
capacity ceilings before allocation; independent Scratch and Retained ceilings
with an existing live allocation; payload-budget versus invalid-material-name
ordering with original typed details; and cancellation/signal panic during a
long payload after rows complete. They assert actual work prefixes, zero
publication and complete physical release. Success allocation counts are not
used as a requirement.

## Source and verification

The candidate changes two production files and the existing Appearance test
module. All three were formatted before the first focused execution and normal
release build. The reviewed draft, timed candidate and integrated source have
identical bytes.

The first focused execution passes all **63** selected tests. Full workspace
nextest passes **2,908 tests, with six existing skips**. Workspace
all-target/all-feature strict Clippy, all 29 doctests, independent Assets
145 tests/one skip, Scene ten tests, fuzz library sixteen tests and all fuzz
binaries pass. Final workspace formatting and diff checks pass. The three
source hashes remain unchanged through these checks.

The normal reference executable is the formatted geometry source at `7caa9d81`,
SHA-256
`93c9033013e358b81a552bd92fdcfad08ee4c2b1dc0e161d85cb7877abf65625`.
The Appearance candidate is
`43f298dd135fae7c79f17ebe11a40f03f906a90972a94c9dd6b3cbcee3891b45`,
5,527,968 bytes. The candidate manifest records 1,013 ordinary-build inputs;
the integrated qualification freeze records 939 inputs. No samples from the
pre-format geometry executable are assigned to this comparison.

## Ordinary comparison

After all agents, builds, tests and recorders end, collect the original eight
cases times four memory endpoints. Each engine retains twenty fresh-child
samples after three excluded warmups. Run reference/candidate and then
candidate/reference. Keep Rust 1.95.0 O3/ThinLTO/one codegen unit/System/unwind,
the original caller clock, fields, precision oracles, billion-unit allowance
and pinned Assimp 6.0.6 at
`a79ff6bbce54d3e01186a918dc6374ed55317426`.

Every original model/precision oracle passes in all four collections. The
[64-row export](2026-11-17-appearance-one-envelope.csv) retains medians, IQRs,
same-collection Assimp values and ratios. Selected medians, microseconds:

| Memory endpoint | Reference R1 / R2 | Candidate R1 / R2 | Assimp in candidate collections R1 / R2 |
| --- | ---: | ---: | ---: |
| OBJ16384 Import | 2,360.6875 / 2,437.9380 | 2,245.4375 / 2,282.7295 | 2,340.0625 / 2,405.1665 |
| OBJ1 Prepare | 35.6460 / 32.0410 | 30.6660 / 32.5420 | 5.2080 / 5.2500 |
| STL1 Import | 67.2090 / 63.8125 | 63.6045 / 63.2710 | 14.7915 / 15.2915 |
| GLB32 Import | 302.6870 / 301.4165 | 298.0415 / 316.0000 | 163.7705 / 170.0000 |

Under the declared screen, an improvement or regression must repeat in the same
direction in both rounds, be at least one microsecond and exceed both
collections' IQRs in each round. There is **one qualifying improvement,
OBJ16384 Import, and zero qualifying regressions**. IQR is a spread measure,
not a confidence interval. STL1024 Import's second-round increase remains in
the export; its first-round direction does not match.

OBJ16384 Import decreases by 115.2500 / 155.2085 microseconds, about
4.88% / 6.37%. This is an observed complete public-call difference. A single
constant-count factory deletion does not establish that the removed wrapper
itself cost that amount: parser and geometry loops are unchanged, and code or
allocator state may contribute. The mechanism is not isolated. Retain the
simpler implementation and the measured whole-call result without claiming
that it resolves the small-call gap.

This report supplies a paired 32-path comparison, not new complete-110, RSS or
archive qualification. The last complete authority remains
[89ff7ea9](2026-11-16-sparse-selected-qualification.md) until the current source
is qualified separately. The parent goal remains active with its original
criteria; the 1.2x aspiration and the actual small-model differences stay open.
