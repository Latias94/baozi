# Reject checked-line work batching

Base is `006793b`. Its native source-borrowed text representation is retained. This subsequent
variant combines boundary-discovery and checked-record byte admission at the existing4096-byte
frontiers, removes each short line's separate charge/poll, checks its complete record including
newline, and keeps long-record before/after and final-record control. It adds no storage, unsafe
code, parser backend, role or work frame. Actual scheduled DecodeWork changes honestly.

All850 affected Import/OBJ/STL/PLY tests pass (run `7befcb9b-6722-4526-9ae4-0aa70aa9054d`);
strict all-target/all-feature Clippy for those four crates and workspace formatting pass. The
comment-continuation fixture retains exact record/token/vertex prefixes, original cancellation,
zero publication and full cleanup. No final integrated qualification is inferred from these checks.

Reference binary is `source-borrowed-text-baozi-probe`, SHA-256
`6642e11fb71d5a18c772f70ca40ef1dc300aa165a5abe56ee57562159ce0f4b6`.
Candidate is `borrowed-line-work-batches-baozi-probe`, SHA-256
`fceca62061d22dfa0268e084ab4a75ac61820b5f97557177ae96f7c9489e6203`.
Both use the identical absolute source path, ordinary release O3/ThinLTO/codegen-one/System/unwind,
original corpus, complete outputs, precision/F32/F64 controls, stage clocks and20fresh children
plus3excluded warmups. Comparison order reverses in round two. No Cargo/tests/other collector
overlaps sampling. Every semantic/precision observation passes.

There are zero repeated gains separated by both sides' IQRs and two repeated losses. Reject this
variant. The [110-row export](2026-11-12-borrowed-line-work-batches-lanes.csv) preserves every
median, IQR and delta. Representative memory medians in microseconds:

| Case and stage | R1 reference → candidate (delta) | R2 reference → candidate (delta) | Separated in both rounds |
| --- | ---: | ---: | --- |
| obj-repeated-16384 import | 2800.209 → 2709.312 (-90.896) | 2832.979 → 2700.374 (-132.605) | no |
| obj-grid-32 extract | 51.833 → 55.376 (+3.542) | 51.813 → 55.396 (+3.583) | regression |
| obj-grid-128 import | 14637.479 → 14054.208 (-583.271) | 14550.208 → 14062.374 (-487.834) | no |
| obj-grid-128 extract | 840.854 → 909.292 (+68.438) | 849.104 → 911.938 (+62.834) | regression |
| obj-grid-128 pipeline | 15430.667 → 14976.958 (-453.709) | 15523.188 → 15051.541 (-471.646) | no |

The source change affects text admission; extraction itself is unchanged. This result does not
identify the cause of those ordinary endpoint regressions. Source-level call reduction is insufficient
to claim a speedup or ignore downstream observations. No rerun or changed threshold is used to rescue
this variant. No full110/RSS campaign is needed for rejected runtime.

The two inspected owned paths (`baozi-import/src/text_input.rs` and OBJ `tests/limits.rs`) are
restored exactly by reversing their saved patch after matching candidate hashes. The isolated
builder had already restored its original1666 inputs independently; no main-tree restore/reset or
unknown user change is involved. Candidate patch/binary, build, source hashes, checks and ordinary
receipts remain under `target/review/format-depth-execution/borrowed-line-work-batches-*`.
The accepted runtime and latest complete qualification remain `006793b`, with67/68 paths above1.2x
and66repeated. The goal remains active; the next bounded architecture cut is canonical payload
release after withdrawing arbitrary-owning-T quarantine from hidden integration.
