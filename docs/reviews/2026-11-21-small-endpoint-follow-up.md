# Small import and edit follow-up

Two isolated changes address work identified in the small-file paths. Both use `f1463650`
as the reference, with the original Assimp 6.0.6 pin, release profile, endpoint clocks and
semantic checks. Each comparison reverses the order in its second round. Each engine and
path retains 20 fresh processes after three excluded warmups. A repeated difference must
exceed both Baozi IQRs and 1 µs, or 150 ns for Extract, in both rounds.

| Candidate and path | Reference Baozi µs, R1 / R2 | Candidate Baozi µs, R1 / R2 | Candidate round Assimp µs, R1 / R2 |
| --- | ---: | ---: | ---: |
| Direct float source · STL1 Import, memory | 56.1455 / 46.7710 | 47.9170 / 52.2500 | 14.2915 / 13.6460 |
| Edit success handoff · OBJ1 Prepare, file | 24.7085 / 24.1665 | 25.0210 / 24.5835 | 5.2710 / 5.3545 |
| Edit success handoff · OBJ1 Prepare, memory | 24.0625 / 24.4585 | 25.0630 / 21.5415 | 5.1250 / 5.0415 |

## Direct float sources

The existing binary STL adapter borrows the source bytes. Its Position and Face Normal readers
fill bounded scalar chunks. On the single-face fixture, Core checks the two chunk counts and
copies 48 bytes into final arrays after checking finiteness. Assimp fills its final arrays in
the facet loop. The isolated shared Core trial fills slices of the final F32/F64 arrays directly.
It keeps both work admissions, the source count check and the finite-value check. The safe
destination needs initialization before the reader borrows it. [Assimp binary STL facet loop](https://github.com/assimp/assimp/blob/a79ff6bbce54d3e01186a918dc6374ed55317426/code/AssetLib/STL/STLLoader.cpp#L473-L562)

All twelve STL comparison paths pass the existing observations in both rounds. No repeated
timing change clears the stated threshold. The candidate also grows the main instruction
section by 8,692 B. The original bounded writer stays in production.

A separate STL-only trial decodes each binary facet once into exact-capacity Position, Face Normal
and optional Color arrays, then transfers them to the checked Core writer. This matches Assimp's
record traversal more closely and changes how long those arrays are live before publication.
Against `be1839c3`, STL1 memory Import is 43.5420 / 44.9580 µs with the shipped writer and
48.2705 / 47.0205 µs with the trial. The matched Assimp medians are 13.3335 / 13.4165 µs.
All twelve paths pass the ordinary model checks, with zero repeated timing changes beyond the
threshold. The facet trial stays isolated, with the other `stl-facet-writer-20261121` receipts.

## Edit success handoff

Core already returns optional edit evidence after consuming the original transaction. The
Postprocess callers now carry that option and the resource observations directly into the
public report. This removes the private `Changed`/`Unchanged` enum and the corresponding
dispatch in geometry and space conversion. The original typed rejection and final control
continue through the existing completion.

All 24 Prepare and Pipeline paths pass both rounds, with zero repeated gains or regressions.
The change is a simplification of result ownership. The normal algorithm and clocks have the
same boundaries. Postprocess nextest passes 377 tests with two skips. Strict Clippy and
formatting pass.

The earlier Processor Trace and selected-page residency treatment still account for a large
part of the remaining first-use difference. The single-face OBJ normal generator executed
3,562 instructions versus Assimp's 4,343, while its whole Prepare interval executed 19,291
versus 7,790. Baozi's extra work includes installation and accepted publication of the fields.
The final scene generation and the report are observable results of that operation. The
binary STL trial isolates one copy inside the writer and finds that it does not explain the
small-file timing difference. [Native attribution](2026-11-21-shared-animation-qualification.md#ordinary-comparison-and-root-placement) · [Page residency intervention](2026-11-15-ordinary-first-use-cost.md#first-access-to-the-actual-image-pages)

Machine-local receipts are under `target/review/format-depth-execution`, with prefixes
`direct-finite-source-20261121` and `postprocess-success-handoff-20261121`.
