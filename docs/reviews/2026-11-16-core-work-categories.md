# Remove unused Core work categories

Remove the public `SceneValidationWork` enum, its re-export, the private authoring-control
arguments that carry it, and the test-only last-category mirror. The only production adapter
ignored this argument; neither accounting, progress nor diagnostics read it. Retaining nine
named categories therefore made the interface larger without adding behavior.

This follows the [single work ceiling](2026-11-16-single-core-work-ceiling.md). All formats and
finite edits retain the same original operation, action closures and ordering, attempted and
completed amounts, weighted control costs, physical admission and errors. Every poll remains
in the same position. This change does not consolidate the separate Core periodic counters;
that requires its own cancellation and error-order analysis.

Twenty-two Core files change. Tests lose only the unused category mirror and one assertion
about it; the corresponding `RootsAbsent` semantic assertion remains. Private test controls
implement the smaller interface. There is no compatibility enum or forwarding shim.

## Verification and limits

Rust 1.95.0, normal workspace target, sequential main-thread commands:

- Core all-feature nextest: 722 passed, four existing skips.
- Workspace all-target/all-feature check: passed.
- Core all-target/all-feature strict Clippy: passed.
- Workspace fmt and diff checks: passed.

The machine-local command receipt is
`target/review/format-depth-execution/core-work-categories-20261116-verification.json`.
The owned-source manifest records the formatted source hashes. No tests, builders or samplers
ran concurrently. No performance campaign is repeated for this deletion, and no latency
improvement is claimed.

The [latest full qualification](2026-11-16-primary-resource-qualification.md) still belongs to
runtime `c95d8e7d` and executable SHA-256
`5b9ebbfc23f5daa837930da624f60b03beeab72d3dcfe16f69c68356b34da59a`.
It is not silently reassigned to this source. Four original paths exceed three times Assimp
in both rounds; the parent goal remains active.
