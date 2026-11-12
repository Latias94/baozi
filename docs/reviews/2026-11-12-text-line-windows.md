# Reuse bounded safe UTF-8 windows for source lines

Keep one checked string window in the existing `TextInputLines` cursor. Short
borrowed lines now slice that window instead of repeating a safe UTF-8
conversion, work admission and poll for every line. Grid128 import and pipeline,
and OBJ16384 import, improve beyond both variants' IQRs in two paired rounds;
there is no repeated regression. This is a measured reduction of repeated text
work, following the rejected direct OBJ cursor. The 1.2-times goal remains open.

The complete selected input still passes the existing text qualification before
the callback. Borrowed windows end on UTF-8 boundaries and contain at most
2,048 bytes. Admit both validation and boundary-scanning work before processing
the window; together those visits are at most 4,096 bytes per batch. Acquired
replacement text reuses its existing `str`, charging only boundary discovery.
When a line crosses the window, retain its original safe `from_utf8` conversion
with work admission and a following checkpoint, bounded by the configured line
limit. Raw/decoded ranges, BOM handling, replacement authority, source pointers
and final control/publication remain on their existing paths. No `unsafe`, heap
backing, line directory, new dependency, parser mode or second owner is added.

The removed per-line conversion charges and polls change work transcripts.
Update ADR 0035 and one exact OBJ limit/cancellation test to describe actual
qualification, window visits and cross-window fallback. Keep its exact Records,
Tokens, semantic prefix, first cause, storage release and zero-publication
assertions. Do not retain a synthetic charge for removed work.

The first affected Import/OBJ/STL/PLY run has 850 passes and two failures out of
852. The new long fixture accidentally inherits a 1,024-byte profile cap; give
that fixture its own 16-KiB cap. The OBJ test still uses its former per-line
DecodeWork formula; derive the new exact window/fallback amount. Both corrected
tests pass on targeted retry; production bytes are unchanged. Strengthen the
fixture to exercise one-, two- and three-byte UTF-8-boundary retreat, a long
cross-window line and CRLF split across a window. All four affected packages'
strict all-target/all-feature Clippy and workspace formatting pass.

The subsequent complete workspace nextest run passes 2,937 tests with six skips,
and all 30 doctests pass. Strict workspace Clippy passes. Public assets tests
pass 144/144 with one skip; scene tests, including the independent format, pass
9/9; the fuzz library passes 16/16 and all fuzz binaries compile. Both public
consumers' strict lint and all maintained format checks pass. Ten real crate
archives and every selected offline registry-consumer build/execution case
pass, including eight independent parser tests. All twelve serial qualification
steps complete successfully; this is local offline rehearsal, not publication.

A bounded static review reports zero confirmed input-driven defects. It records
the initial fixture's alignment/CRLF coverage gaps, subsequently addressed by
the parent. It does not certify tests or performance. The runtime source is
unchanged from that review; only the fixture and exact old transcript assertion
change afterward.

Measure against accepted `1c62f1b` using the same absolute isolated source path,
Rust 1.95.0, O3, ThinLTO, one codegen unit, System allocation and unwind. Each
endpoint uses 20 fresh retained children and three excluded warmups; round two
reverses reference/candidate order. Keep original input, semantic and precision
checks. Builds, tests, samplers and collectors are serial.

Selected memory medians in microseconds; delta is after minus before. Assimp
is independently measured at pinned 6.0.6 in the candidate round.

| Endpoint | Round | Before | After | Delta | Assimp | After / Assimp |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Grid128 import | 1 | 13,156.187 | 11,981.188 | -1,174.999 | 7,681.709 | 1.560 |
| Grid128 import | 2 | 12,808.459 | 11,843.688 | -964.772 | 7,591.771 | 1.560 |
| Grid128 pipeline | 1 | 13,267.187 | 12,126.938 | -1,140.250 | 8,481.667 | 1.430 |
| Grid128 pipeline | 2 | 13,030.000 | 12,160.917 | -869.083 | 8,525.959 | 1.426 |
| OBJ16384 import | 1 | 2,808.479 | 2,640.708 | -167.771 | 2,498.979 | 1.057 |
| OBJ16384 import | 2 | 2,802.792 | 2,652.438 | -150.354 | 2,501.458 | 1.060 |

Grid128 import decreases by 8.9% / 7.5%; OBJ16384 import decreases by
6.0% / 5.4%. The fixed 55 memory paths establish three repeated gains and zero
regressions. Eight separate glTF declaration-scaling paths establish no repeated
gain or regression, as expected for a shared text-line change outside JSON
admission. These observations do not prove every text format is faster.

Two additional complete 14-case, 110-path rounds have 58 / 57 paths above
1.2 times, with 55 repeated paths; 19 / 18 paths exceed three times. Current
memory results include:

| Endpoint | Baozi R1 / R2 (us) | Assimp R1 / R2 (us) | Ratio R1 / R2 |
| --- | ---: | ---: | ---: |
| Grid128 import | 11,840.021 / 11,884.626 | 7,453.042 / 7,501.730 | 1.589 / 1.584 |
| Grid128 pipeline | 12,121.605 / 12,013.229 | 8,410.396 / 8,328.105 | 1.441 / 1.442 |
| OBJ16384 import | 2,775.313 / 2,726.584 | 2,594.125 / 2,583.959 | 1.070 / 1.055 |
| GLB32 import | 468.271 / 462.791 | 145.145 / 155.812 | 3.226 / 2.970 |
| One-triangle STL import | 115.333 / 114.645 | 15.416 / 17.625 | 7.481 / 6.505 |
| One-triangle OBJ prepare | 61.188 / 59.688 | 5.458 / 5.479 | 11.211 / 10.894 |

Five independent Darwin whole-child RSS comparisons use three fresh children
per engine, with no timing qualification attached:

| Input | Baozi bytes | Assimp bytes | Ratio |
| --- | ---: | ---: | ---: |
| OBJ16384 | 16,285,696 | 26,853,376 | 0.606 |
| Grid128 | 25,346,048 | 38,043,648 | 0.666 |
| GLB32 | 5,636,096 | 3,031,040 | 1.859 |
| PLY F64 neighbors | 4,227,072 | 4,440,064 | 0.952 |
| STL1024 | 4,489,216 | 2,818,048 | 1.593 |

All pass the separate three-times RSS ceiling. The full qualification and
consumer/archive verification receipts remain under
`target/review/format-depth-execution/text-line-windows-*`. The 126 paired rows
and 220 complete comparison rows are in `2026-11-12-text-line-windows-lanes.csv`
and `2026-11-12-text-line-windows-full-lanes.csv`. The measured executable
SHA-256 is `27fc5609d87437e0fd7713023683bb6a0e6ed95429114d693f292080d18dcda2`.

The current large-OBJ and small-STL/preparation residuals require new CPU
attribution after this retained change. Do not reuse the rejected cursor's CPU
shares as current costs, or attribute fixed small-import overhead to missing
worker threads without measuring it.
