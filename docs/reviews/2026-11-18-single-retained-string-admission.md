# Admit retained strings through their final writers

Format parsers and Core's final writers charged the same cumulative
`CanonicalStringBytes` quota. Temporary copies, predictions and repeated texture
references therefore consumed final-output quota in addition to the actual
retained text. Remove the two parser work classes. The existing Core writers
remain the single owner of actual retained-string admission.

The accounting correction applies to STL, OBJ/MTL, PLY and glTF. The binding and
resolved-URI cleanup belongs to glTF.

The [implementation plan](../plans/2026-11-18-single-retained-string-admission-plan.md)
starts at `809071d1c3e20e51e5e7101785d7099adc087be8`. The parent format-depth goal
remains active, including its unresolved small-input timing differences. Assimp
stays pinned to 6.0.6, `a79ff6bbce54d3e01186a918dc6374ed55317426`.

## Actual failure and ownership

One 4,096-byte texture name shared by four material bindings rejects an 8,192-byte
cap on the accepted source. Its early format preflight multiplies the shared name
by its uses. A first local correction to that preflight exposes a second real
failure: parser and final-writer charges produce a typed Ledger attempt of
8,836 bytes against the same 8,192-byte cap. Both failed receipts remain. The fix
does not raise the cap.

Import already configures Core's semantic-byte dimension as
`ImportDimension::CanonicalStringBytes`. Final geometry, appearance, node,
deformation, animation, spatial and profile writers admit their actual text before
allocating it. Profile text includes source/resource labels, metadata keys and
string values. Geometry's parent admission covers its complete text pool; child
writers with zero semantic bytes use that same parent admission.

Remove `ImportWorkClass::StringBytes` and
`ImportWorkClass::CanonicalStringBytes`, their mappings and all callers. Keep the
actual Import dimension, configured limit and original typed Ledger rejection.
Actual source copying uses `WorkUnits`. Whole-source-string limits, bounded UTF-8
chunks, physical scratch capacity, meaningful predependency lower bounds,
cancellation and first-cause handling remain. An unchanged OBJ state name already
has a bounded comparison, so its subsequent charge-only byte traversal disappears.
No Core production code, compatibility variant, second ledger or bypass mode is
introduced. Baozi-owned contract versions remain `v1`.

glTF preflight counts selected image, sampler and texture names at their actual
owners. A binding adds its own source key and texture reference. It does not retain
another texture name or image URI. The no-longer-consumed resolved-URI string map
is removed; acquisition retains actual resource identities. Material construction
uses the already-qualified selected texture map instead of rediscovering image
resources and URI/name lengths for every binding.

The first extended run catches a real regression from removing that map: data-URI
images enter the external-resource loader. Add an explicit data-URI exclusion and
rerun the original metadata-owner case with the new boundary tests. Do not replace
that distinction with a successful external lookup or change dependency policy.

## Public behavior and migrated assertions

The original 8,192-byte fixture now succeeds with one image, one texture and four
bindings. All bindings reference that texture and retain their four exact source
keys. Public metadata contains its complete 4,096-byte name once at the texture
owner, with no diagnostics or loss evidence.

A separate node fixture has exactly 304 retained text bytes: 256 name bytes, its
six-byte source label and three fourteen-byte source-format labels. It succeeds
at 304 and returns the original typed
`Scope::Ledger(LimitExceeded { CanonicalStringBytes, value: 304, limit: 303 })`
one byte below. The selected 4,096-byte texture name also still rejects an
impossible 4,095-byte cap before dependency I/O.

The first full workspace run finds three old OBJ assertions coupled to removed
parser charges. Migrate real copy cancellation to the actual `WorkUnits` prefix,
preserving the last/prior UTF-8 chunk, cancellation and first-cause assertions.
Remove 72 parser-only bytes from the exact group-metadata quota and strengthen its
typed attempted-value/limit assertion. The MTL fixture previously defined an
unreferenced material; use a referenced 128-byte material name, first verify its
actual public retention, then assert denial under a 64-byte final-text cap.
The small former cap had rejected unrelated profile metadata, so retain that
intermediate failure rather than claiming the old fixture proved material quota.

PLY retains its explicit metadata lower bound before construction. Its cancellation
calibration now identifies that source preflight's original resource-limit class;
the metadata comparison-batch and completed-prefix assertions remain. STL keeps
whole-name bounds while removing predictions and a fictional copy of its fixed
binary label. Its real entity admissions remain.

An independent bounded diff review identifies the two stale OBJ limit assertions
above and no additional production defect. The parent fixes and executes them;
the review is source-only and is not a second test receipt. All four agents are
closed before ordinary collection.

## Verification

The final integrated workspace run passes 2,938 tests across 168 binaries with six
existing skips. Its first run passes 2,935 and fails the three migrated OBJ cases;
those original logs remain. The corrected three focused cases and the complete
workspace both pass. All 29 workspace doctests also pass.

Strict workspace Clippy passes with all targets/features and warnings denied.
Workspace and independent formatting checks pass. Assets passes 145 tests with
one existing skip; Scene passes ten, including the independent format; the fuzz
library passes sixteen and all fuzz binaries compile.

Actual offline package rehearsal passes twelve feature configurations and their
executables, the independent-format eight tests and direct glTF eight with one
existing export-only ignore. All ten archives contain the exact 616 current Rust
members and the ten current README files. The 1,071-input source freeze remains
unchanged through these checks.

## Ordinary comparison

The ordinary Rust 1.95 release executable has SHA-256
`5b9602f2a82993ab5abb6ac6fadef7aecbfbfc8589c7175bb3e67635f3969377`.
Its 605 runtime inputs match the qualification freeze. The build uses the same
absolute isolated source, O3, ThinLTO, one codegen unit, System allocator and
unwind profile as the previous comparison.

Both original 14-case rounds cover all 110 paths, with twenty successful measured
children per engine and path after three warmups. The original field, precision
and input checks pass. Both rounds have 57 paths faster than Assimp. The numbers
at or below 1.2x are 65 and 67, with 42 paths above 1.2x in both rounds. OBJ1 file
Prepare, OBJ1 memory Prepare and STL1 memory Import exceed 3x in both rounds.
The timings establish current absolute values. Attribution requires a paired
comparison with the reference source.

| Original endpoint | Baozi R1 / R2 (µs) | Assimp R1 / R2 (µs) | Ratio R1 / R2 |
| --- | ---: | ---: | ---: |
| OBJ1 Prepare, file | 29.6460 / 30.1250 | 4.7710 / 5.0210 | 6.214 / 6.000 |
| OBJ1 Prepare, memory | 31.3330 / 30.6045 | 5.2085 / 5.0205 | 6.016 / 6.096 |
| STL1 Import, memory | 66.0625 / 67.6455 | 15.5415 / 16.0835 | 4.251 / 4.206 |
| GLB32 Import, memory | 280.9170 / 280.4375 | 157.0000 / 152.9165 | 1.789 / 1.834 |
| GLB32 Extract, memory | 5.8130 / 6.2710 | 7.2705 / 7.3120 | 0.800 / 0.858 |
| Grid128 Pipeline, memory | 10,452.7290 / 10,617.1245 | 8,482.4160 / 8,601.1250 | 1.232 / 1.234 |
| OBJ16384 Extract, memory | 42.1460 / 42.3960 | 174.0210 / 173.7915 | 0.242 / 0.244 |
| PLY F64 neighbors Import, memory | 91.4165 / 95.5625 | 130.2920 / 134.0415 | 0.702 / 0.713 |

The [220-row export](2026-11-18-single-retained-string-admission-complete-lanes.csv)
records every median, IQR and ratio. The five Darwin whole-child peak RSS cases
use the original Pipeline endpoint and three fresh children per engine. All five
ratios pass 3x.

| Input | Baozi (MiB) | Assimp (MiB) | Ratio |
| --- | ---: | ---: | ---: |
| OBJ16384 | 14.891 | 25.625 | 0.581 |
| Grid128 | 24.219 | 36.297 | 0.667 |
| GLB32 | 4.594 | 2.906 | 1.581 |
| PLY F64 neighbors | 3.547 | 4.266 | 0.832 |
| STL1024 | 3.656 | 2.688 | 1.360 |

The [RSS export](2026-11-18-single-retained-string-admission-rss.csv) records
bytes. Local `single-retained-string-admission-20261118-*` receipts retain
the runtime and qualification inputs, ordinary build and restoration, raw
timing samples, RSS samples and all test executions. U9 remains open on the
three timing paths.
