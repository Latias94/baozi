# Borrow the declared GLB BIN prefix

The glTF loader can read the selected GLB buffer from the immutable primary snapshot. It no
longer allocates and copies the complete declared BIN prefix before decoding selected accessors.
On a 12 MiB GLB whose default scene uses only a small prefix, memory import improved by
0.813 / 0.841 ms in two comparisons built at the same source path. Whole-child peak RSS fell
by 12,615,680 bytes. This is a large-buffer result; the regular small GLB lanes do not show a
repeatable import gain.

## Ownership and accounting

`load_buffers` borrows only the declared prefix after checking actual chunk length, then checks
control before handing the view to normalization. Short and missing chunks retain their format
failure. Chunk padding outside the declared buffer is not addressable. A borrowed BIN still has
primary source identity zero; accessor selection, sparse validation, encoded image retention,
and the complete input digest remain on the existing paths. The borrow cannot escape the import
session. Canonical values and retained encoded images still have their own checked storage.

Base64 buffers keep their decoded metered owner, while external buffers keep their acquired
snapshot. All three loaders establish their declared view before returning. The duplicate common
length check, temporary BIN vector, two copy forwarding functions and full-buffer copy
DecodeWork are removed. A regression grows the declared BIN from 128 to 256 KiB with the same
selected geometry; DecodeWork remains the same, and the input manifest still measures the
entire original GLB.

## Ordinary contrast

The supplemental corpus extends the regular GLB1 with a second scene that is not selected.
Its mesh has either 65,535 or 1,048,575 vertices in the same BIN. The selected draw, two
placements, three copied tuples, attributes and analytic expectations remain those of GLB1.
Assimp 6.0.6 and both Baozi workers pass those checks. This corpus is separate from the 14-case
acceptance matrix. The two ordinary rounds use three discarded warmups and 20 alternating
Baozi/Assimp pairs per lane, reversing the reference/candidate campaign order in round two.

Times for the 12 MiB case are median milliseconds, with IQR in parentheses. Source and candidate
are built with Rust 1.95, ThinLTO, one codegen unit and the System allocator at the same path.

| Endpoint | Reference R1 | Candidate R1 | Reference R2 | Candidate R2 |
| --- | ---: | ---: | ---: | ---: |
| Memory import | 6.857 (0.241) | 6.044 (0.279) | 6.863 (0.279) | 6.022 (0.259) |
| File import | 8.065 (0.129) | 7.026 (0.142) | 7.970 (0.214) | 7.112 (0.230) |
| Memory pipeline | 6.887 (0.163) | 6.069 (0.164) | 6.924 (0.250) | 6.017 (0.047) |
| File pipeline | 8.155 (0.255) | 7.154 (0.157) | 8.123 (0.123) | 7.094 (0.174) |

All four decreases exceed both endpoint IQRs in both rounds. The smaller supplemental case
moves down without meeting that repeat criterion. All 56 affected regular lanes pass semantics
and show no repeatable difference beyond both endpoint IQRs in either direction. In the separate
Darwin `/usr/bin/time -l` memory-pipeline capture, three retained pairs per case give these
Baozi whole-child peak medians:

| Supplemental BIN case | Reference bytes | Candidate bytes |
| --- | ---: | ---: |
| 768 KiB | 8,667,136 | 7,864,320 |
| 12 MiB | 44,072,960 | 31,457,280 |

The large case's observed drop is close to the removed 12 MiB allocation. The measurement is
whole-process RSS and ineligible for timing; it does not isolate a heap stage.

## Build-path control

The first two comparisons used the previously qualified baseline built at a different absolute
path. They found four repeated unchanged-prepare regressions, including OBJ and F64 PLY, whose
execution does not call the changed glTF code. A 516-child direct contrast reproduced those
differences. These are retained as observed results, not discarded samples.

Rebuilding the accepted source at the candidate's actual build path changed the linked
preparation caller even though all 1,118 compared Rust, workspace, asset-consumer and candidate
dependency inputs were byte-identical to the earlier baseline. The earlier caller spans 20,568
bytes; the same-path reference and candidate both span 20,484 bytes at the same address with
matching instruction mnemonics. Linked call/data operands are not all byte-identical. A direct
contrast between the two builds of the accepted source reproduces the same direction on the four
lanes, beyond both IQRs. Thus those regressions do not isolate a change in runtime source. The
individual microarchitectural cause is still unknown.

With build path controlled, those four differences are inside dispersion in direct and
ordinary comparisons. One direct STL1 memory preparation contrast still rises by 0.728 µs
beyond both IQRs; the ordinary rounds move by −0.125 and +0.355 µs within dispersion. No repeated
ordinary regression is established. This is a reason to build future causal A/B pairs at the
same absolute source path; it is not a production prewarm, linker flag, or timing-boundary change.

The candidate SHA-256 is
`1d94eb46527f5d64e6c877049d40ec996f6c69ee4405484cbf996b4858981c21`; the same-path reference is
`f8ae6b4bab714e4d133160269aec34bb4625fc88ed8aac214264719cf625d478`.
The exact patch, source hashes, binary manifests, ordinary and memory observations, and static
comparison are under `target/review/format-depth-execution/glb-borrowed-bin-*`.

## Integrated checkpoint

The production source is `e5660d1`. Rust 1.95 workspace nextest passes 3,678 tests with six
existing skips, and all 78 doctests pass. Strict workspace Clippy and formatting pass. The asset
consumer passes 142 tests with its existing skip. The scene consumer passes nine tests with
the existing explicit all-format expectation. The first scene invocation incorrectly used the
default OBJ/STL expectation; the corrected invocation changes only that environment value.
Offline packaging passes ten archives, 12 consumer configurations and eight independent format
tests. All three changed crate source entries in the glTF archive match the measured source.

Both complete 14-case, 110-lane rounds pass semantics on the promoted candidate against Assimp
6.0.6. Timing is still above 3x in 42 / 44 lanes, with 42 breaches repeated: eight import,
18 prepare, 11 extract and five pipeline. The additional repeated lane compared with the
previous source checkpoint is one-face OBJ memory extraction. Its medians move from
2.104 / 2.083 µs to 2.250 / 2.355 µs, within the observed IQRs. It still fails the absolute 3x
criterion; the cross-build difference does not establish a regression from the BIN change.
The [full lane export](2026-11-11-borrowed-glb-bin-lanes.csv) preserves each engine's values.

The five prescribed Darwin whole-child memory checks all pass:

| Case | Baozi median bytes | Assimp median bytes | Ratio |
| --- | ---: | ---: | ---: |
| OBJ repeated 16,384 | 15,892,480 | 26,836,992 | 0.592 |
| OBJ grid128 | 31,637,504 | 38,010,880 | 0.832 |
| GLB32 | 6,651,904 | 2,932,736 | 2.268 |
| F64-neighbor PLY | 5,062,656 | 4,407,296 | 1.149 |
| STL repeated 1,024 | 5,308,416 | 2,752,512 | 1.929 |

U9 remains open on timing. The complete comparison tasks, thresholds and control pin are
unchanged.
