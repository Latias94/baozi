# Current format-depth qualification

The [changed-only preparation follow-up](2026-11-19-changed-preparation-only.md)
now owns the final source's full timing/RSS/archive qualification at `a667a919`.
This report retains its original `1a2b82f9` source and observations.

Runtime `1a2b82f93c2071c95a9c8e12035477ef5677032f` integrates the shared
source-progress simplification, the independent review's ownership/correctness
repairs, published-glTF admission corrections and authored/effective rotation
separation. All Baozi-owned unpublished contracts remain v1. The production
format set remains STL, OBJ/MTL, PLY and glTF/GLB.

The ordinary Rust 1.95/System/unwind release executable has SHA-256
`5ecdb8ec7841afa751de4b471052bfd24cff35108aa570f09f5bcd36990738f3`.
Its 603 runtime inputs and all 1,080 qualification inputs match exact commit
blobs. The established isolated build source is restored after compilation;
the production checkout is unchanged. Two independent review drafts remain
outside this work's commits.

## Behavior and actual packages

- Workspace nextest passes 3,057 tests with six existing skips, run
  `e0afad3c-0af4-4944-8edd-280a238188e5`. Assets passes 159/one skip.
- All ten broad quality steps pass: 32 doctests, strict all-target/all-feature
  workspace and Assets Clippy, Renderer CPU 40/26 explicit-GPU skips, Scene 10
  with the four expected formats, direct glTF eight/one skip, fuzz library 16,
  all fuzz binaries and formatting.
- A subsequent two-file glTF Vec3-envelope correction passes all 566 glTF
  tests, strict glTF Clippy, Assets 159/one skip and workspace formatting.
  Earlier disk-full and damaged-cache attempts stop before tests and remain
  recorded separately from that successful retry.
- The final official [38-input differential](2026-11-19-authored-effective-rotation.md)
  accepts 26/29 zero-error inputs, including all eight unchanged official
  samples, and rejects all nine invalid controls. Three typed camera/image
  capability limitations remain. This finite check is not full conformance.
- Ten actual `.crate` archives match all 618 Rust members and ten READMEs
  byte-for-byte. Twelve feature configurations build and execute from extracted
  packages. The independent format passes eight tests and direct glTF passes
  eight with one existing export-only ignore. No registry publication occurs.

Machine-local source and package receipts use the prefix
`target/review/format-depth-execution/current-format-depth-20261119-`:
`committed-source-association.json`, `candidate-build-manifest.json`,
`package-source-freeze.json`, `package-verification.json` and
`archive-source-verification.json`. Broad/final affected behavior receipts
remain in `authored-effective-rotation-20261119` under the same evidence root.

## Ordinary timing and memory

Both original 14-case/110-path rounds finish with every model/precision oracle
passing. Each engine/path has twenty retained fresh children after three
excluded warmups. All task agents, toolchains and other collectors are closed
before collection. Assimp remains 6.0.6 at
`a79ff6bbce54d3e01186a918dc6374ed55317426`, with a separate F64 PLY control;
input bytes, fields, normal policies, release settings and caller clocks are
unchanged. Each round has 56 paths faster than Assimp and 64 within 1.2x.
Forty-six exceed 1.2x in both rounds; five/three exceed 3x, with three repeating.

Medians below are microseconds, round one / round two. The
[220-row export](2026-11-19-current-format-depth-complete-lanes.csv) includes
both engines' IQRs for every path. These are current-source observations,
not a paired before/after treatment establishing a speedup from the latest
rotation repair.

| Memory endpoint | Baozi, R1 / R2 | Assimp, R1 / R2 | Ratio, R1 / R2 |
| --- | ---: | ---: | ---: |
| OBJ1 Prepare | 30.8540 / 29.4795 | 4.7080 / 4.6665 | 6.554 / 6.317 |
| STL1 Import | 66.0835 / 54.8125 | 16.2080 / 13.5415 | 4.077 / 4.048 |
| GLB32 Import | 250.6875 / 254.7705 | 152.4585 / 144.9995 | 1.644 / 1.757 |
| Grid128 Pipeline | 10,005.2295 / 10,151.8125 | 8,536.8545 / 8,545.3750 | 1.172 / 1.188 |
| OBJ16384 Extract | 41.5415 / 41.8120 | 175.8335 / 178.2920 | 0.236 / 0.235 |

The three repeated 3x failures are OBJ1 Prepare file/memory and STL1 Import
memory. File OBJ1 Prepare measures 26.5625/27.3745 us versus
4.9160/4.7290 us. The two additional first-round failures are Grid2 Prepare
file at 1.2085/0.3955 us and F64 PLY Prepare memory at 1.0625/0.3335 us;
neither exceeds 3x in round two. No threshold failure is discarded as noise.
The tiny main paths also have broad dispersion: OBJ1 memory Prepare's IQRs
are 9.91675/10.02125 us for Baozi and 1.6560/1.41725 us for Assimp; STL1
memory Import's are 19.8335/21.59425 versus 5.1985/4.4800 us.

All five separate same-method Darwin whole-child peak-RSS medians remain
below 3x, with three successful children per engine/case. The
[five-row byte export](2026-11-19-current-format-depth-rss.csv) preserves
the original observations; ledger peak is not substituted for process RSS.

| Pipeline memory case | Baozi bytes | Assimp bytes | Ratio |
| --- | ---: | ---: | ---: |
| OBJ16384 | 15,663,104 | 26,886,144 | 0.583 |
| Grid128 | 25,493,504 | 38,076,416 | 0.670 |
| GLB32 | 4,882,432 | 3,063,808 | 1.594 |
| F64 PLY | 3,784,704 | 4,472,832 | 0.846 |
| STL1024 | 3,899,392 | 2,818,048 | 1.384 |

## Product boundary and remaining work

A bounded independent read-only audit maps current R1–R9/R11, U1–U8 and
AE1–AE4 to actual production owners and test assertions, finding no confirmed
missing implementation in that scope. It also checks the follow-up regression
owners and authored/effective rotation obligations. The source and receipt
mapping is machine-local
`.git/baozi-review/format-depth-execution/current-format-depth-20261119-product-audit.md`.
Its inspection is not another test run. Explicit-adapter GPU texel readback and
the excluded Native suite are not claimed by the rotation run's receipts;
earlier evidence retains its original source. Unchanged pinned Assimp controls
retain their separate qualification.

AE1 remains the mixed selected OBJ handoff in Assets `selected_obj_depth`;
AE2 is exact PLY Face/Corner projection in facade `format_domain_postprocess`;
AE3 is selected nonzero-ordinal glTF with skins/morphs/animation in Assets
`deformation_seams`; AE4 is the independent nested-dependency format in Scene
`external_format`, now also exercised from the current actual archives.
All execute in the current relevant suites. Publication class/code fallback
retains its internally constructed-error evidence boundary; actual final
cancellation is separately executed. No artificial publication-fault framework
is introduced to enlarge that claim.

The parent goal remains active on the original timing requirement. Current
RSS, behavior, extension and package results do not erase the three repeated
slow paths or establish the 1.2x aspiration. The next performance decision
must use current endpoint attribution and complete real responsibility
changes, with shared and format-local costs kept distinct.
