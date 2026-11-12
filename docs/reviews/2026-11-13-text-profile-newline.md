# Reject profile-specific standard-library newline search

Reject this two-file candidate and restore accepted runtime `b7aa582` exactly.
All 852 affected Import/OBJ/STL/PLY tests, strict affected-package Clippy and
formatting pass, but two ordinary paired rounds establish zero repeated gains
and two OBJ16384 regressions. Eight glTF scaling paths establish no repeated
change. No profile flag or alternate scanner is retained.

The current accepted CPU samples show about 8% of Grid128 import in
`TextInputLines::next`, with representative hot offsets in its scalar CR/LF
boundary loop. The candidate propagates the actual profile's private
`allow_cr` fact through qualification, conformed text and line iteration.
When isolated CR is forbidden, the fully qualified admitted string window uses
`str::find('\n')`, treating a preceding CR as CRLF and preserving the existing
lookahead for a window ending in CR. Profiles that genuinely allow isolated
CR keep their original double-delimiter grammar. Work amounts, admission
windows, polling, raw ranges and long-line safe conversion are unchanged.
No dependency, unsafe code, directory, new public option or backend is added.

Existing tests additionally cover empty CRLF records, CR/LF at neighboring
window-edge positions, a CR-only profile ending at EOF, and rejection of a
lone CR in an LF-only profile. Their success establishes the exercised grammar
and coordinate behavior, not a faster linked implementation. Matching release
assembly calls the standard library's `CharSearcher::next_match` from the
line-cursor function. The mature library entry point still incurs its actual
dispatch and setup cost on short records; it is not an inline byte-search
claim.

Compare against the accepted line-window binary through the same absolute
isolated source path, Rust 1.95.0, O3, ThinLTO, one codegen unit, System
allocation and unwind. Each endpoint has 20 fresh retained children and three
excluded warmups. Round two reverses reference/candidate order; all original
input, output and precision checks pass. Cargo, tests, samples and collectors
are serial. A repeated change must exceed both variants' IQRs in both rounds.

Selected memory medians in microseconds. Delta is candidate minus reference;
Assimp is separately measured in that candidate round.

| Endpoint | Round | Before | Candidate | Delta | Assimp | Candidate / Assimp |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| OBJ16384 import | 1 | 2,716.605 | 2,808.209 | +91.604 | 2,580.208 | 1.088 |
| OBJ16384 import | 2 | 2,720.375 | 2,843.500 | +123.125 | 2,590.875 | 1.098 |
| OBJ16384 pipeline | 1 | 3,928.500 | 4,021.646 | +93.147 | 3,340.334 | 1.204 |
| OBJ16384 pipeline | 2 | 3,879.730 | 4,060.750 | +181.021 | 3,398.959 | 1.195 |
| Grid128 import | 1 | 12,222.334 | 12,514.896 | +292.562 | 7,704.792 | 1.624 |
| Grid128 import | 2 | 12,051.334 | 12,369.209 | +317.875 | 7,763.167 | 1.593 |

The Grid128 deltas do not separate from both IQRs in both rounds. The
OBJ16384 import and pipeline regressions do. Do not keep the candidate because
its ratios happen to be below or close to 1.2; retention compares with the
accepted implementation doing the same work.

The full 126 paired rows are in `2026-11-13-text-profile-newline-lanes.csv`.
The exact two-file patch, freezes, test/lint logs, matching assembly and
restoration decision are under
`target/review/format-depth-execution/text-profile-newline-*`. Candidate
executable SHA-256 is
`00de9990e9a89b2cb14b1eddf9a8b35df1b268fa1896db34fac11c9901b5ee31`.
No new full 110-path or RSS qualification is run for this rejected candidate.
Continue fresh-child stage attribution of small-import fixed costs; the
accepted line-window result and the open 1.2-times goal are unchanged.
