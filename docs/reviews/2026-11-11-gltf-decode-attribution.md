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
