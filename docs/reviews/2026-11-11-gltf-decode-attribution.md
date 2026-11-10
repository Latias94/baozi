# glTF document decoding on the accepted runtime

The current GLB32 document decoder is too small a measured opportunity to justify the proposed
primitive-member cursor experiment. Its entire root decoder accounts for about 5.8% of this
instrumented pipeline; repeated primitive-member discovery is an unmeasured subset. Global
validation is smaller still. No production decoder or validation change is retained.

## Source and method

The accepted runtime remains `abb387816309d4c714e5bccc88c90f075b2ab977`. Documentation HEAD was
`11e9d76ffb78b7c3dd743a712eefea0ce20d97bc`; the main working tree was clean. An isolated source
copy reused the four existing glTF phase boundaries and added children for `Decoder::root` and
global document validation. The real public memory pipeline still imports, prepares and copies
the selected position/normal/UV fields, with normal policy `preserve`.

GLB1 and GLB32 each ran three discarded fresh children and 20 retained fresh children. Their order
alternated. Only the marker clocks and thread-local state were prewarmed. No Cargo, tests or
sampler ran concurrently. Every one of the 46 children passed the existing collector's analytic
source expectations and F32 tolerance checks, including widths, draw/placement/tuple counts,
bounds, area, normals, UVs, translations and copied-output byte counts.

The diagnostic binary SHA-256 is
`ca24bdc09a8281e778af73d6236a659af8d60c56cb742d4862e129f9971498b6`.
Its manifest binds the actual Cargo artifact, 1,656 frozen inputs and 506 compiled workspace
inputs, verified before and after the build. The first build failed because the temporary driver
called a nonexistent `Fields::parse`; the corrected driver uses the current explicit enum.
The failed build and original snapshot remain separate from the successful second build.

## Observations

Values are retained-child median microseconds, with IQR in parentheses. Each span executes once
per child. Actual dynamic nesting supplies self time; the inclusive document row contains its
two decoder/validation children and must not be added to them.

| Boundary | GLB1 median (IQR), us | GLB32 median (IQR), us |
| --- | ---: | ---: |
| JSON admission | 37.896 (7.208) | 100.250 (13.781) |
| Document decode, inclusive | 35.604 (8.334) | 55.688 (12.281) |
| Root decoder child | 32.750 (7.500) | 51.438 (11.240) |
| Global validation child | 2.500 (0.761) | 3.917 (0.917) |
| Document decode, self | 0.396 (0.095) | 0.396 (0.124) |
| Selected preflight, resource closure and buffers | 50.730 (11.166) | 68.229 (14.625) |
| Normalization | 68.958 (14.646) | 244.646 (6.198) |
| Full public pipeline | 475.021 (83.406) | 887.480 (125.907) |

These are instrumented diagnostic observations. Markers change code layout and incur their own
cost. Endpoint values do not qualify an ordinary speedup or replace the
[accepted runtime's complete timing checkpoint](2026-11-11-accepted-runtime-checkpoint.md).
Medians of children need not sum exactly to their parent's median.

## Decision and remaining work

The proposed cursor would avoid repeated outer primitive-member discovery while preserving its
existing value-decoding order, escaped-key semantics and admission. The complete root decoder's
51.438 us is only an upper bound for that subset. The present measurements do not support paying
for a production contrast, and do not justify fusing global, selected and physical-buffer checks
that establish different facts. Global validation's 3.917 us cannot explain the remaining gap.

Normalization and JSON admission are larger measured format boundaries. Their internal costs
and any genuinely repeated physical work still need attribution before another implementation.
The existing locator-buffer, catalog and execution-layout experiments remain rejected.

All eight owned diagnostic overlays, including the two new files and changed diagnostic lockfile,
were checked against their frozen hashes and removed from the isolated source. Main source was
never modified. The current accepted runtime and operation terminal-cause precedence are unchanged.
The goal remains active with the same 43 repeated ordinary timing failures.

Machine-local evidence uses `target/review/format-depth-execution/gltf-decode-attribution*`:
the successful build manifest, both source snapshots, preserved binary, raw child outputs, summary
and decision. Ownership and exact cleanup receipts are in
`.git/baozi-review/format-depth-execution/gltf-decode-attribution/`.

## JSON admission follow-up

A second isolated diagnostic added three children of JSON admission: the scanner, duplicate-key
qualification and source-map finishing. It used the same accepted runtime, two real inputs,
three discarded warmups and 20 retained fresh children per case. All 46 children again passed
the existing semantic expectations. No build, test or sampler ran concurrently.

| JSON boundary | GLB1 median (IQR), us | GLB32 median (IQR), us |
| --- | ---: | ---: |
| Admission, inclusive | 39.354 (8.553) | 102.625 (12.022) |
| Scanner child | 26.354 (5.812) | 57.792 (6.812) |
| Duplicate-key child | 8.126 (0.812) | 36.209 (4.437) |
| Source-map finish child | 1.167 (0.177) | 4.646 (0.626) |
| Admission, self | 3.584 (1.199) | 3.729 (1.290) |

The scanner owns syntax, Unicode, index construction, source ranges and canonical key hashing.
Duplicate qualification owns decoded key identity, including escaped/literal equivalence;
source-map finishing orders the existing lookup tables. The child times do not establish that
one of these entire responsibilities is redundant. Key hashing is an unmeasured subset of the
scanner, and no current evidence prices a replacement or a safely removed repeated scan.
These observations do not justify another JSON implementation experiment.

The second diagnostic binary SHA-256 is
`50a5e55808dc8a14d246bf3e19c1db50c65ca2be83e0bbee13ea26faf2796c75`.
Its build binds 1,657 frozen inputs and 506 compiled workspace inputs. All nine owned isolated
overlays were hash-checked and cleaned; main runtime source was never changed. Separate raw
outputs, source snapshot, binary, summary and decision use the `gltf-json-attribution*` prefix,
with ownership/cleanup under `.git/baozi-review/format-depth-execution/gltf-json-attribution/`.
The different marker layout means these endpoint medians cannot be compared as ordinary wins
with the earlier six-span diagnostic. U9 and its existing target remain open.
