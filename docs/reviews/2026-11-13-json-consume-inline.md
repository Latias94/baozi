# Reject forcing the private JSON consume helper inline

Reject this one-attribute candidate at the first three-case ordinary price check. It removes the intended machine-code calls but establishes **zero repeated gains and zero repeated regressions**. Object4096 changes 803.833 / 797.667 to 779.125 / 793.083 us, well within both paired IQRs; the smaller cases have nominal increases. Do not retain a forced inline hint without a demonstrated endpoint benefit.

Reference runtime is accepted commit `217c5a1008ed2dde91d55c24c8ce62807ddea8ee`, binary `16556f15415e8b0a1fda2b4bbc801455979933e786b4ce684a9f0fc65d9ae2d1`. Documentation base is `bb4a188a3e3ed8f59d8215399d80d3e18b62c505`. Candidate binary is `440aea5971b161e9f1a7493c80bcc696ab06d03c0738db49d10b0c787f8998ee`. Assimp remains 6.0.6 at `a79ff6bbce54d3e01186a918dc6374ed55317426`.

The only source edit is `#[inline(always)]` on the existing private `JsonScanner::consume`. A byte comparison verifies that its body, syntax, storage, budget and control logic remain unchanged. The normal release build succeeds. No mirrored unit tests or new test framework were added for a compiler hint. The ordinary collector's full analytic geometry and precision checks pass for every fresh child.

## Actual linked mechanism

The reference has a standalone 344-byte named `consume` span and six direct `scan_string` calls to it. The candidate has neither the named symbol nor those calls. The named `scan_string` address span grows from 1,388 to 1,628 bytes; summed named `JsonScanner` spans grow from 26,520 to 27,696 bytes. Whole executable sizes are 5,586,304 / 5,586,208 bytes. Named spans include alignment and cannot establish exact instruction or cold-page cost. Removing a named CPU leaf does not remove the work that was in its body.

## Ordinary result

[All six observations](2026-11-13-json-consume-inline-lanes.csv) retain absolute medians, IQRs, differences and Assimp ratios. Each path has 20 fresh retained children and three excluded warmups. The variant order reverses in round two, with identical source path, Rust 1.95 O3/ThinLTO/one codegen unit/System/unwind profile and public clock. Repeated changes must exceed both IQRs twice.

| Case | Before μs R1 / R2 | Candidate μs R1 / R2 | Candidate − before μs R1 / R2 | Assimp μs R1 / R2 | Candidate / Assimp R1 / R2 |
| --- | ---: | ---: | ---: | ---: | ---: |
| gltf-key-objects-1 | 238.042 / 233.646 | 253.938 / 239.417 | 15.896 / 5.771 | 127.896 / 128.730 | 1.985 / 1.860 |
| gltf-key-objects-256 | 290.333 / 274.708 | 315.167 / 289.917 | 24.834 / 15.209 | 158.583 / 144.375 | 1.987 / 2.008 |
| gltf-key-objects-4096 | 803.833 / 797.667 | 779.125 / 793.083 | -24.707 / -4.583 | 341.604 / 349.812 | 2.281 / 2.267 |

This first locating experiment does not justify a larger fixed55/dependency8/final110/RSS campaign. No result for those unrun sets is claimed. The one owned source path is checked against its application hash before restoring the exact original bytes; the restored SHA-256 is `71c6dc95e9197bcf2c595a19ce08cb96321d119ba7974c50f911c1d271b1bcef`. The rejected attribute is absent.

The remaining gap is not explained by this helper's call boundary alone. Continue the independently audited raw-only JSON descendant index cut: Object4096 currently has 8,270 index rows, including 8,192 descendants with no production reader. These are source-derived counts, not a speedup. The existing iterative grammar, duplicate-key checks, UTF-8, real nesting/token/work limits, raw payload ranges and cancellation must still execute. The separate draft has not yet been applied or qualified. Baozi/Assimp <= 1.2 remains open.
