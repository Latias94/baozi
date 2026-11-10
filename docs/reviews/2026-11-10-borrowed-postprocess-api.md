---
title: Borrowed direct postprocess interfaces
date: 2026-11-10
plan: ../plans/2026-11-10-1234-refactor-format-depth-extension-plan.md
baseline: 2ef2c9cefbe571c7664ad34939c7003b875db01e
---

# Borrowed direct postprocess interfaces

Direct preparation, triangulation, normal generation, tangent generation and space conversion now
accept `&mut ValidatedScene` and return `Result<PostProcessReport, PostProcessRunError>`. Every
returned error preserves the caller's original root, generation and readable values. An unchanged
success leaves that root in place. A changed success constructs its complete report after source
borrows and invocation cleanup end, then swaps the root once. No fallible step follows the swap.

The unreleased `PostProcessRunOutcome` and `PostProcessRunFailure` wrappers, their exports and
Scene recovery/unpacking paths are deleted. The original owned invocation errors, terminal
residue, resource evidence and independently retained reports remain. All repository consumers,
including the standalone lifecycle fuzz library, use the borrowed interface. This implements
KTD10/R9/R11 as an interface replacement; it does not claim to eliminate the remaining large
inline invocation error or establish a general speed improvement.

## Verification

Rust 1.95.0 qualification for the integrated source:

- Workspace all-feature nextest: 4,006 passed, six existing manual skips.
- Asset consumer: 142 passed, one existing manual skip; Scene consumer: nine passed, including
  the independent binary format.
- Standalone fuzz library: 16 passed, retaining generation/digest/stale-ID/cancellation and
  actual resource assertions.
- Workspace, asset consumer and Scene consumer strict all-target/all-feature Clippy passed.
  The changed fuzz library passed strict Clippy. An extra all-target fuzz check found the
  pre-existing `match_like_matches_macro` lint in `fuzz_targets/registry_detection.rs:237`;
  that unrelated target was not changed.
- All workspace doctests and the workspace/consumer formatting checks passed.
- Independent adversarial review found one omitted fuzz consumer; it was migrated and the
  finding resolved. No production atomicity, cleanup, ownership or precision defect remained.

Machine-local logs and the independent review are under
`target/review/format-depth-execution/borrowed-operation-*` and
`.git/baozi-review/format-depth-execution/borrowed-operation-review.md`.

## Ordinary measurements

The fixed release binary uses the same System allocator, ThinLTO and one codegen unit as its
baseline. Cargo's actual executable path was read from compiler-artifact JSON. Its SHA-256 is
`c5509aaf757b9f12b64686cc0950f760461933019145597a89e094bf6fa2479c`.
The source snapshot includes all 1,093 recorded inputs; production inputs were checked before
and after the build. The later fuzz-only migration does not compile into this binary.

Two serial ordinary rounds each completed 36 memory-input lanes, with three discarded fresh
warmups and 20 retained fresh paired observations. All semantic observations succeeded. No
competing build, test or profiler ran during retained timing. Fields, normal policy, target
selection, report/target destruction and endpoint clocks remain unchanged.

Representative Baozi medians and IQRs, in microseconds:

| Case / endpoint | Round 1 median (IQR) | Round 2 median (IQR) |
| --- | ---: | ---: |
| STL1 preparation | 2.625 (0.656) | 2.500 (0.802) |
| GLB32 preparation | 3.542 (0.730) | 3.438 (0.719) |
| OBJ16384 pipeline | 6,178.333 (194.760) | 6,218.125 (267.105) |
| OBJ128 import | 20,177.479 (545.729) | 20,097.896 (397.573) |

Most changes against the baseline overlap dispersion. These runs support retaining the simpler
interface without a broad performance regression; they are not a performance-winning runtime
rewrite under the plan's separate improvement criterion.

A separate Darwin `/usr/bin/time -l` run retained three fresh whole-child pipeline observations
per selected case. It is ineligible for speed claims. Ratios are Baozi median / Assimp median:

| Case | Whole-child RSS ratio |
| --- | ---: |
| OBJ16384 | 0.636 |
| OBJ128 | 0.850 |
| GLB32 | 2.503 |
| F64 PLY neighbors | 1.309 |
| STL1024 | 2.185 |

Assimp remains pinned to 6.0.6 at `a79ff6bbce54d3e01186a918dc6374ed55317426`, with a
separately built F64 control. These affected-path observations do not replace the final two
14-case/110-lane rounds or final package-artifact qualification. The overall performance goal
remains incomplete.
