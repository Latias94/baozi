# Current large OBJ import attribution

The accepted field-owned runtime is `fffdfd0` plus its evidence export in `b471989`.
The isolated diagnostic build records HEAD `b471989` and its actual dirty source inputs; only
public-test/document maintenance differs from that runtime when captured. No production source
or ordinary binary is replaced by the diagnostic. The later token-batch experiment is separate.

## Method

Eight coarse spans cover primary text, whole-document records, scene assembly, segment geometry,
OBJ authoring/submission, common submission, actual Core tables and remaining relations.
Only diagnostic TLS and clocks are primed. No timer runs per line, token, scalar or comparison.
Four existing OBJ cases use three excluded warmups and twenty retained fresh children in rotating
order: all 92 children pass the maintained analytic/precision checks. No Cargo, test, sampler or
second collector overlaps capture. The diagnostic binary SHA-256 is
`bc9e03d280a12890c7519835ed60263553e187182320df6e2fbe95bade4d95cc`.

Inclusive parents contain children; do not add them or subtract independent medians. Residuals
below are subtracted in each actual child before summarizing. The text residual includes input
qualification, recoveries, cleanup and remaining call overhead; it is not a pure UTF-8 price.
The scene-assembly residual includes material setup, segment assembly and cleanup. Common
completion residual includes profile completion and publication work outside the table/relation
spans. Instrumentation changes linked code and cold behavior, especially in tiny cases. These
observations locate work and remain ineligible for ordinary speed qualification.

## Medians in microseconds

| Observed boundary | OBJ one face | OBJ 16,384 repeated | OBJ grid 2 | OBJ grid 128 |
| --- | ---: | ---: | ---: | ---: |
| Whole import | 177.750 | 3452.271 | 151.479 | 16920.104 |
| Primary text, inclusive | 20.562 | 2487.916 | 23.541 | 12847.333 |
| Record parsing | 10.521 | 2098.354 | 14.959 | 9676.750 |
| Paired text-envelope residual | 9.979 | 378.834 | 8.729 | 3202.354 |
| Scene construction, inclusive | 107.438 | 856.062 | 85.833 | 3296.521 |
| Segment geometry/remapping | 5.188 | 112.875 | 7.917 | 987.667 |
| Paired scene-assembly residual | 8.334 | 604.438 | 7.771 | 966.917 |
| Paired OBJ authoring residual | 16.562 | 14.833 | 12.333 | 16.917 |
| Common submission, inclusive | 77.396 | 128.042 | 58.230 | 1297.125 |
| Actual Core tables | 57.917 | 109.271 | 43.938 | 1271.042 |
| Actual remaining relations | 4.875 | 4.667 | 3.500 | 5.854 |
| Paired common-completion residual | 14.667 | 13.937 | 11.125 | 20.084 |

For grid 128, record parsing is about 9.68 ms and the text-envelope residual about 3.20 ms,
compared with 1.27 ms actual Core tables and 5.85 us remaining relations. Thus central relation
deletion cannot recover the large import gap. For repeated 16,384, record parsing is about
2.10 ms, text residual 0.38 ms, scene assembly residual 0.60 ms and Core tables 0.11 ms.
The source decoder and its real normalization dominate that case too. Small imports retain a
substantial fixed construction/session component; this evidence does not extend a large-file
conclusion to all tiny formats.

## Next concrete owner cut

The accepted release assembly for `baozi_format_obj::obj::parse` calls `TextInputLines::next`,
charges the record, and then writes all 64 empty token descriptors before scanning that line.
Each descriptor is 40 bytes on this target. In the observed executable these stores begin at
`0x1001b2108`, before scanning at `0x1001b2630`; the source is the local `[Token { ... }; 64]`
in `obj::tokenize`. This is actual emitted repeated initialization, not a performance estimate.
The earlier document-owned token vector is already present. The newer bounded token-admission
change introduced this separate per-line batch; moving it does not repeat the older vector
ownership experiment or change scanning/grammar.

Move the same batch into the existing document TokenBuffer, initialize it once and reuse it
with disjoint field borrows. Each used slot is overwritten before the current length is read,
and the trailing stale slots remain unread. Keep 64-token admission, exact work/bytes, all source
ranges, early-wide/blank/comment/recovery behavior, cancellation and the original document borrow.
No heap allocation, new token representation, small-record backend or unsafe operation is needed.
Then qualify the unchanged 55-memory-lane endpoints in both orders. Fewer emitted stores alone
do not establish a time gain.

Machine-local receipts use `obj-current-cost-*` under `target/review/format-depth-execution/`,
including all 92 observations, source hashes, the temporary overlay, build and restoration record.
The accepted parse disassembly is `obj-current-accepted-parse.asm`. A preparatory collector
string replacement initially caused a NameError before any child ran; its map initialization was
corrected before the complete capture. No source or ordinary observation was changed by that fix.
