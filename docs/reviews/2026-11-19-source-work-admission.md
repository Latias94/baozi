# Admit linear parser work at actual source progress

The four format adapters previously maintained independently adjustable lexical
token/record totals, and several tokenizers additionally admitted each word's
bytes after their source scanner had already admitted the record/window. These
counts had no common output meaning: Records meant text lines, PLY element rows,
binary STL facets, or JSON containers. They also made every short STL/MTL word
enter mutable operation admission and cancellation control.

The new unpublished v1 contract removes that source-shape policy and duplicate
token-byte debit. Actual input bytes, source/record work, individual lengths,
semantic output quantities, owned capacity, nesting and bounded control remain.
Metadata and light policies are explicit output limits. This is a shared
responsibility change with format-owned scan cadence, not a fast STL bypass.
It does not complete the remaining original performance goal.

## Evidence and selected responsibility

The [current ASCII attribution](2026-11-19-ascii-stl-token-cost.md) uses accepted
runtime `6a9ba55f` and qualifies both native samples and the unsuccessful
temporary-token representation trial. Admission self work is 22.65%/23.58% of
warm exclusive samples. Replacing only temporary span storage has no stable
ordinary elapsed benefit and is exactly withdrawn.

Two bounded source audits examine the actual quota consumers and every current
count-producing format loop. They find no distinct required lexical-total
resource beyond admitted source progress/input/storage and existing real output
limits. The source-shape rejection knobs are genuine existing behavior and are
intentionally removed; absence of an application example alone is not the
argument. Individual token/line limits remain because they bound actual string
storage and noninterruptible numeric conversion input.

Before selecting the complete cut, one isolated valid-input experiment retains
the original token directory, math and output while omitting lexical counts and
per-token admission. The two reversed controls produce:

| Memory Import | Accepted reference R1 / R2, us | Isolated omission R1 / R2, us |
| --- | ---: | ---: |
| ASCII1,024 | 640.3540 / 640.5000 | 553.0000 / 558.2710 |
| ASCII16,384 | 8944.5625 / 8804.2915 | 7292.9375 / 7294.1040 |

All original model/precision observations pass and both differences exceed both
endpoint IQRs in both rounds. The diagnostic intentionally omits cumulative
source quotas and the former per-word poll cadence. It is not full behavioral
acceptance, a retained executable or a production speedup claim. The complete
implementation and its separate verification below own those conclusions.

Assimp 6.0.6 at `a79ff6bbce54d3e01186a918dc6374ed55317426` is the ordinary
reference. Its actual STL/OBJ/PLY loops advance source cursors and construct
output without a generic lexical-quota service on each item. Its STL parser
still performs copies and per-face index allocations. Baozi uses the mature
source-progress responsibility placement while keeping its actual precision,
source/error ownership and cooperative-control capabilities. Missing threads
and the programming language are not established causes of this measured cost.

## Final contract and format duties

Import removes `ImportDimension::{Tokens, Records}`,
`ImportWorkClass::{Tokens, Records, TokenBytes}`, `max_tokens`, `max_records`,
the profile total-token hard cap and selected-format token tightening. There
are no aliases, compatibility paths or replacement lexical counters.
`TextHardCaps::new` takes four ordered arguments: raw bytes, decoded UTF-8
bytes, line-index bytes and canonical-string bytes. All built-in and public
callers use that constructor.

`max_metadata_entries` and `max_lights` each default to the former shared
record limit of 100,000,000. Selected glTF extras use the metadata limit before
dependency IO; complete Core metadata uses the same limit independently and
keeps its original typed validation error. Selected unique light definitions
use the light limit before preparation/dependency IO. These are separately
applied output ceilings, not a new aggregate budget or Import count row.

| Adapter | Retained work and control | Deleted lexical work |
| --- | --- | --- |
| ASCII STL | Existing LineBytes admission before each line, shared text windows, explicit 4 KiB tokenizer polls, actual facet output and original owned backing | Record total and per-word count/byte-work admission; each word still checks its length before storage or conversion |
| Binary STL | Original preamble/50-byte record work, at-most256-facet scan batches and real Face/Vertex/cell quantities | Records member of the mixed batch |
| OBJ/MTL | Existing 4 KiB source scan admission, direct individual lengths, metered token/string storage and real semantic work | Source record total, token counts and duplicate token-byte sums/debits |
| PLY | Checked payload arithmetic, zero-width binary rejection, actual ASCII record progress, numeric/length guards, row/property/list/refill polls and real output/storage admission | Aggregate declared-record quota/sum-only overflow and lexical batch totals/duplicate byte debit |
| glTF/GLB | Same typed event reader, source ranges, 4 KiB consumption, depth256, numeric lengths, duplicate-key comparisons and pre-IO output checks | JsonStats, quota-only predictions, count publication and its flag |

The unchanged STL token directory remains the actual representation; the
earlier neutral inline-span trial is not reintroduced. PLY's ordinary binary
scalar decode still has no per-scalar WorkUnits debit: admitted payload bytes,
checked progress, actual output/storage and bounded polls constrain it. Empty
output-quantity batches still poll. JSON key comparison keeps work admission
because it can revisit source bytes. Nothing adds a prepaid work protocol,
generic accounting service, second ledger or validation proof framework.

Attempted work totals and source-shape acceptance intentionally change. Parser
admission still does not claim completion of arbitrary parser bodies. Retained
resource failures keep original typed details. Final control, real
Validate/DraftBuilt facts, physical ownership/cleanup, failed-edit recovery and
Requested/first-trusted cause precedence are unchanged.

## Executed correctness and extension checks

Three disjoint source workers implement OBJ/MTL, STL/PLY and glTF; main owns the
shared Import contract and integration. All are closed before measurements.
A bounded independent review reports zero actionable defects across23 exact
production/context blobs, verified against the final production bytes. It does
not replace execution or claim a library-wide certification.

The first full nextest attempt stops in test compilation: one new glTF test
calls ExactSizeIterator's `is_empty`, unstable on the fixed Rust1.95. It runs
no tests. Only that assertion changes to stable `next().is_none()`.
The second source freeze records all1,071 qualification inputs. On that source,
workspace nextest passes all2,995 tests across168 binaries, with six existing
skips, run `75f8e84b-8124-4747-aba7-fae82b58365e`. Thirty doctests and formatting
pass. A separate review session briefly holds the artifact lock during docs;
its process finishes naturally and is neither changed nor terminated.

The real source tests preserve control/admission/error obligations while
retiring assertions whose only subject was the removed policy. PLY now checks
large missing payloads, actual per-element size overflow, zero-count versus
positive zero-property binary elements in both byte orders, and physical EOF
for zero-property ASCII rows. glTF tests distinguish exact/zero/one-below
selected metadata/light limits before IO from complete Core metadata rejection.
OBJ adaptive cancellation fixtures use actual length/work/vertex boundaries,
and Import's batch tests use real scalar-cell limits while preserving denied
prefix, zero writes/submission, original cause and cleanup assertions.

Strict all-target/all-feature workspace Clippy with `-D warnings` also passes
on that unchanged source. Independent consumers, matched ordinary controls and
final complete qualification are still in progress at this draft checkpoint.
No final elapsed or RSS conclusion is recorded here before those observations
complete.
