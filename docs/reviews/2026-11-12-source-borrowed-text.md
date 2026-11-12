# Borrow qualified source text and discover records forward

Base is `f9d71d5`. The preceding retained-sharing cut establishes no separated elapsed-time gain.
Current OBJ attribution instead locates substantial text preparation around record parsing. Assimp
6.0.6's `ObjFileImporter::InternReadFile` passes an `IOStreamBuffer` into forward record parsing;
it does not require Baozi's complete decoded String and complete line directory. Baozi already has
the immutable primary/dependency source owner. The new interface removes those duplicate owners.

## Ownership and API

`ConformedTextInput<'session, 'source>` holds either borrowed source bytes or one actual acquired
decoded-text owner. Valid UTF-8 also borrows when replacement mode is enabled. BOM handling skips
the original prefix; newlines and Unicode are not normalized. Only actual maximal-subpart replacement
requires acquired text. Source and session lifetimes remain distinct, including short-lived MTL
snapshots. `DiagnosticSource::path/bytes` return their original source-lifetime borrows.

The complete selected surface is still qualified before its callback. Qualification checks UTF-8,
ASCII/controls, allowed newlines/BOM, raw and logical decoded bounds, and content-line limits. It
stores only actual replacement metadata with original raw line/column and raw/decoded spans. Delete
the full line-start directory, capacity/count replay and the separate emission classifier. An actual
replacement copies accepted valid runs and emits U+FFFD into the exact acquired output length.
Metadata can allocate before a later semantic rejection; all real growth overlap remains bounded.

`lines()` returns a fallible `TextInputLines`, advanced by `next(context)?`. Each returned view
borrows the input independently of cursor/context loans. Multiple cursors and restarts remain legal.
The cursor records forward raw/decoded offsets and reconciles replacement length differences.
Recovery classification retains original pointer identity, source order, mandatory BOM ordering and
complete disposition, independently of cursor progress. Callback failure retains its precedence.

The whole-text `text()` accessor is removed. Qualification, acquired copying and line boundary scans
poll in4096-byte blocks. Safe Rust must check each actual returned line with `from_utf8`; this final
conversion has before/after checkpoints and the existing configured maximum line length (default
1MiB). It does not claim an internal4096-byte UTF-8 conversion bound. There is no whole-source
poll-free conversion or unsafe-policy exception. All real scans/conversions are charged; no strict
single-pass or unchanged work-total claim is made.

Logical decoded and line bounds apply to both storage arms. Borrowed text has no fabricated
`DecodedTextBytes` reservation. The original source remains attributed once; actual acquired text,
allocator slack, replacement metadata and growth overlap keep their original physical owners.
PLY retains its outer record cursor and stops at its original header/body/ignored-tail boundary;
binary payload is never qualified as text. OBJ/MTL/ASCII STL still qualify their complete surface.
All format parsers use the same new input and line view, with no compatibility backend.

## Verification

The all-target/all-feature workspace check passes. The final workspace run passes 2,924 tests
with six skips; 30 doctests pass. Assets pass 142/142 (one skip), scene 9/9, fuzz library 16/16,
and all fuzz binary checks pass. Strict workspace/consumer Clippy, formatting and the offline archive consumer rehearsal pass.
All twelve maintained gates are complete. No elapsed-time or RSS result is claimed before the
same-path release comparison finishes.

Actual failures exposed during implementation:

- The replacement-vector scanner needed an explicit session lifetime; one ownership fixture still
  used the removed whole-text accessor. Both compile errors were corrected.
- The old comment-continuation fixture fixed a two-pass total. It now counts actual qualification,
  forward boundary and checked-line work while retaining exact token/record/vertex prefixes,
  cancellation and cleanup. Two metadata-cap tests now require the original detailed
  `LineIndexBytes` live Ledger error, with its actual value and one-byte-under limit. Both targets pass.
- Strict Clippy flags the 16-byte borrowed arm versus the existing 256-byte acquired owner. A narrow
  allowance keeps this once-per-callback owner inline and avoids adding another allocation.
  Two test-only `clone` calls on Copy options were also removed. These lint fixes change no runtime
  behavior; successful workspace/doc tests were not repeated solely for them.

The bounded source review finds one extra linear replacement walk after the last line-conversion
checkpoint. It is removed: the raw record end follows directly from the last replacement's absolute
raw end plus its decoded tail; a line without replacements uses its original raw start. This uses
already stored coordinates and adds no callback, loop or policy. The corrected algorithm is included
in the passing final workspace run.

Tests retain actual source-pointer reuse, original raw/decoded record ranges, BOM/newline/Unicode,
replacement authority/order and independent recovery, complete-source conformance, logical
one-byte-over limits, acquired storage and cleanup. Foreign line cursors reject before reading,
including after exhaustion. Full-directory capacity and fixed allocation/two-pass schedules are
retired along with their implementation.

Local logs and source/build manifests use `source-borrowed-text-*` under
`target/review/format-depth-execution/`. Failed checks remain in the verification receipt. The first
Clippy log path was reused by its retry; its actual diagnostic and that overwrite are recorded in
`source-borrowed-text-clippy-closure.json`, without claiming the initial raw log was preserved.


## Ordinary affected comparison

Reference is the direct-retained-sharing runtime, SHA-256
`19e67b7ecde9763046aa92c02024a63df0c0c2266af5ee736ef9f9f6a54284ce`.
Candidate is `source-borrowed-text-baozi-probe`, SHA-256
`6642e11fb71d5a18c772f70ca40ef1dc300aa165a5abe56ee57562159ce0f4b6`.
Both use the same absolute isolated source path, release O3/ThinLTO/codegen-one/System/unwind,
original corpus, complete outputs, precision checks, F32/F64 controls and stage clocks. Each path
uses 20 fresh children after three excluded warmups; order reverses in round two. No Cargo,
tests or other sampler overlaps collection. Every semantic and precision observation passes.

There are zero repeated gains and zero repeated losses separated by both sides' IQRs. This
ownership/API change establishes no elapsed-time improvement. The
[110-row affected export](2026-11-12-source-borrowed-text-memory-lanes.csv) preserves medians,
IQRs and deltas. Representative memory medians in microseconds:

| Case and stage | R1 reference → candidate (delta) | R2 reference → candidate (delta) | Candidate / Assimp R1 / R2 |
| --- | ---: | ---: | ---: |
| obj-repeated-16384 import | 2881.834 → 2910.417 (+28.584) | 2859.646 → 2859.584 (-0.062) | 1.175x / 1.136x |
| obj-grid-128 import | 14416.041 → 14291.979 (-124.062) | 14293.854 → 14258.854 (-35.000) | 1.895x / 1.897x |
| obj-grid-128 pipeline | 15293.209 → 15244.375 (-48.834) | 15312.000 → 15230.334 (-81.666) | 1.837x / 1.828x |
| gltf-shared-32 import | 519.458 → 515.083 (-4.375) | 541.375 → 523.208 (-18.166) | 3.377x / 3.297x |
| stl-repeated-1 import | 116.729 → 117.500 (+0.771) | 117.251 → 112.875 (-4.375) | 6.620x / 6.504x |
| ply-f64-neighbors pipeline | 209.520 → 184.562 (-24.958) | 198.541 → 203.917 (+5.375) | 1.152x / 1.308x |

## Complete current-source qualification

Both complete 110-path rounds pass all original semantic/precision checks. Paths above 1.2x are
67/110 and 68/110, with 66 repeated breaches. The preceding complete source was 70/69 with 68
repeated; these independent campaigns do not establish a causal timing gain. The goal remains
open. The [220-row complete export](2026-11-12-source-borrowed-text-full-lanes.csv) retains every
actual median and IQR. Representative memory medians in microseconds:

| Case and stage | R1 Baozi / Assimp | R2 Baozi / Assimp | R1 / R2 ratio |
| --- | ---: | ---: | ---: |
| obj-repeated-16384 import | 2939.312 / 2558.146 | 2866.833 / 2538.916 | 1.149x / 1.129x |
| obj-grid-128 import | 14305.124 / 7393.000 | 14403.750 / 7527.167 | 1.935x / 1.914x |
| obj-grid-128 pipeline | 15273.646 / 8178.688 | 15550.334 / 8371.750 | 1.867x / 1.857x |
| gltf-shared-32 import | 516.937 / 157.333 | 508.854 / 153.688 | 3.286x / 3.311x |
| stl-repeated-1 import | 128.188 / 17.542 | 124.124 / 17.020 | 7.307x / 7.293x |
| ply-f64-neighbors pipeline | 198.937 / 150.083 | 180.938 / 146.792 | 1.326x / 1.233x |
| obj-repeated-1 prepare | 62.625 / 5.646 | 57.709 / 5.604 | 11.093x / 10.298x |

Five separate Darwin whole-child RSS medians use the original three-child method. All satisfy
the independent 3x memory bound. The preceding source's same-method values are shown as observed
before/after medians; this is not a two-round matched RSS intervention. Values are bytes:

| Case | Previous Baozi → current Baozi (delta) | Current Assimp | Current ratio |
| --- | ---: | ---: | ---: |
| obj-repeated-16384 | 16,809,984 → 16,269,312 (-540,672) | 26,853,376 | 0.606x |
| obj-grid-128 | 28,655,616 → 25,378,816 (-3,276,800) | 38,043,648 | 0.667x |
| gltf-shared-32 | 5,603,328 → 5,570,560 (-32,768) | 3,047,424 | 1.828x |
| ply-f64-neighbors | 4,161,536 → 4,177,920 (+16,384) | 4,472,832 | 0.934x |
| stl-repeated-1024 | 4,440,064 → 4,456,448 (+16,384) | 2,818,048 | 1.581x |

Retain this unit for one source-backed input representation, independent source/session lifetimes,
actual zero acquired storage on valid text, and deletion of the duplicate decoded copy/directory.
The large-grid RSS median falls from 28,655,616 to 25,378,816 bytes; no general elapsed-time win is
claimed. Source hashes still match the qualified candidate after collection.

The next narrow timing candidate is the concrete short-line service cost: the fallible cursor
currently adds a separate DecodeWork admission and poll to every line, beyond its already admitted
4096-byte boundary scan. Admit the real boundary/checked-record byte work together at existing byte
frontiers, preserving genuine long-line and final control. This is planned only and must receive
its own same-path affected comparison. Canonical payload-destructor quarantine remains a separate
bounded backlog; it will not be overlaid onto this qualified source during that experiment.
