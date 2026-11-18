# Copy opaque retained payloads in bounded byte spans

A real public OBJ/MTL/encoded-image bundle exposed per-byte action
administration in final Scene storage. Reusing the existing bounded byte-copy
path changes its 4-MiB image import from roughly 22.8 ms to 0.7 ms in both
reversed comparisons, with the same byte-based work, owned capacity and exact
output. This is a common opaque-payload correction, not a format-local parser
optimization or a repair of the original tiny-model first-use gap.

## Located cause and Assimp reference

The reference is runtime `3b25eb2c`. Its separate release bundle probe has
SHA-256 `a45daad5712ed42ee96c437ae665734a0ab367b499e59207065a430964942456`.
The original public bundle uses one OBJ face, nested MTL, one encoded image
referenced by Diffuse and Opacity bindings, three physical opens and detached
Scene output. Image bytes remain opaque; no pixel decoding is part of this
task. Namespace and payload setup precede the complete `read_asset` clock.

A successful locating run with a 64-MiB image records 67,113,966 completed
work units. Native `sample` obtains 149 main-thread stacks: 148 descend through
appearance retention, mostly into action admission/completion. This is a
finite sampling observation, not a percentage price or a speedup measurement.
Source inspection closes the mechanism: image retention calls generic
`append`, which invokes `run_unit`/`push` separately for every byte. No semantic
image interpretation requires those independent operations.

Assimp 6.0.6 at `a79ff6bbce54d3e01186a918dc6374ed55317426` separates image
payload transfer from typed scene descriptors. Its glTF `ImportEmbeddedTextures`
uses `Image::StealData()` for `aiTexture::pcData`, rather than a semantic
callback per encoded byte. Default Assimp OBJ/MTL import records image paths;
embedding is separate. Consequently these bundle values are a Baozi
before/after result, not an Assimp-equivalent texture-bundle comparison.

## Actual implementation and behavior

Generalize the existing final-text byte helper into `append_bytes`, returning
its real `TableRange<u8>`. Text callers wrap that range as text when needed.
Use that same helper for final encoded-image bytes, opaque metadata Bytes,
and the actual metadata-compaction copy. The same 256-byte maximum, original
byte-weighted action mechanism and capacity checks apply; numerical scalar,
source projection, row and index validation remain with their original writers.

Before each chunk, check actual receiving length/capacity and admit its entire
byte amount. Copy with `extend_from_slice`, which cannot grow past the
already admitted capacity. Normal return completes those bytes; refusal or
unwind completes no chunk. Polling stays bounded by the existing weighted
control allowance. Opaque payload bytes consume Work, not the semantic-text
quota. Actual output storage and dependency acquisition remain real copies;
no source Arc is retained inside the final Scene and no input limit is removed.

The initial regression fails with 1,026 scalar actions for a 1,025-byte image.
It now checks one descriptor action plus five bounded byte admissions, exact
bytes/work and release when the second chunk is refused. Existing actual
cancellation/signal-unwind tests continue to exercise completed rows and one
partial payload chunk; the signal is armed at its new actual chunk boundary.
Original typed cause, no DraftBuilt, no publication and full allocation release
assertions remain.

Old test counters called every byte-span callback a string. Image and metadata
byte counts now join that category, so those test-only names/assertions are
updated to copied bytes; complete logical work stays unchanged. An initial
new-test allocation assertion counted its own retained observation Vec; its
capacity is prepared outside the measured payload lifetime. One missed
test-field rename causes a real compilation failure, then is repaired. All
failed receipts remain beside the successful ones. Core/Postprocess passes
1,114 tests with six existing skips, run `f030a7d3-8dad-409f-aaf7-af91df66fee8`.
Integrated workspace nextest subsequently passes 2,957 tests with six existing
skips, run `15ca2f0d-9bb9-46d9-9192-e91d77cc358f`. All workspace doctests and
strict all-target/all-feature Clippy pass. Assets passes 145 tests with one
existing skip, Scene passes ten, fuzz passes sixteen library tests and all
binary checks. Workspace fmt and diff checks pass. The final ordinary release
executable is `74ccec2a315e7b439d845259522b07f2ad27ea1f703224009a2baca959417b7e`;
its 602 inputs and the 1,069 integrated verification inputs remain frozen.
It is distinct from the matched bundle executable used below and has not run
a new original110 campaign.

## Matched complete-import results

The candidate release probe SHA-256 is
`58911936af7d2fca2899c350b2be7f27f59fdd7cf555973ae24d1fa4ce698e74`.
Both probes use the identical private caller, Rust 1.95/O3/ThinLTO/CGU1/System/
unwind settings, payloads, options and endpoint. The reader mode transparently
wraps the memory provider's opened Arc in an ordinary reader in both binaries;
the immutable mode uses its actual shared capability. This wrapper is part of
each same-mode comparison, not a model of another library's IO.

Each row retains twenty fresh children after three excluded children. Round
one runs reference then candidate; round two reverses the binary order. All
368 children pass exact geometry/image/owner/resource checks. No task-owned agent,
toolchain, profiler or other collector competes. The
[sixteen-row export](2026-11-18-bounded-opaque-byte-copy-bundle.csv) records
all absolute medians, inclusive-quartile IQRs, capacity and work ranges.

Values are microseconds, round one / round two:

| IO / image bytes | Reference | Candidate | Reference / candidate |
| --- | ---: | ---: | ---: |
| Reader / 64 | 100.5000 / 93.6460 | 105.6875 / 103.6670 | 0.951 / 0.903 |
| Immutable / 64 | 104.4585 / 93.3130 | 108.9375 / 95.5210 | 0.959 / 0.977 |
| Reader / 4,194,304 | 22,562.9995 / 22,194.8335 | 703.4580 / 682.4375 | 32.074 / 32.523 |
| Immutable / 4,194,304 | 22,815.2710 / 22,807.6245 | 730.0625 / 687.7295 | 31.251 / 33.164 |

Both large-image gains exceed both endpoint IQRs in both rounds. Small-image
nominal increases remain explicit and do not separate: reader differences
are +5.1875/+10.0210 us against candidate IQRs 18.7190/22.23925 us; immutable
differences are +4.4790/+2.2080 us against 41.5425/22.74975 us. This does not
establish small-input equivalence or a stable regression.

Large-image invocation-owned peaks remain 8,416,238 bytes for reader mode
and 8,416,110 for immutable mode, with staging 27,199 bytes. Both versions
retain the same median completed work: 4,195,567 reader / 4,195,566 immutable,
with the same small cache-probe variation. The improvement comes from removing
millions of byte-sized action boundaries, not from reducing the admitted bytes
or hiding completed work. This experiment does not measure whole-process RSS.

Dependency snapshot sharing has a complete separate ownership design but is
not implemented in this treatment. The next complete archive, original110 and
five-RSS campaign will qualify the integrated Node/resource-observation
follow-ups. No new original110, whole-process RSS or archive result is claimed
for this unit. The previous complete campaign belongs to `5fbdb5d1`, and the
parent goal remains active.
