# Remove unused selected-edit state after the bounded source review

The current selected-edit path retains three source-dependency columns with no production
reader and recomputes an owner layout already stored by its source-bound profile plan.
Delete both responsibilities in their common Core owner. This is a small maintenance cut,
not a demonstrated remedy for the ordinary small-model performance gap.

The independent OBJ1 Prepare review follows the complete consumer, Postprocess discovery and
normal kernel, Core mapping/writer, metadata closure and publication. It compares the actual
Assimp 6.0.6 `GenSmoothNormals` path, separately from its inactive flat-normal path. It finds
no new large removable traversal. The separate STL1 Import reader confirms twelve source
float components decoded once and finite-checked once, no reached projection path, five final
relation row actions and a moved actual Scene. It likewise finds no new dominant deletion.
These negative results narrow the investigation; they do not explain the remaining latency.

## The two current consumers

`LocalMapping` still initializes and records Position, UV and Smoothing indices after the old
profile consumer disappeared. Normal/Tangent mapping, destination counts, names, evidence and
metadata use other fields. Remove the three write-only columns, their initializers and their
recording branches. Keep the existing dependency traversal, index-domain checks, actual
Normal/Tangent duplicate handling, output membership and writer checks. Mapping storage
admission already derives its actual byte count from `size_of::<LocalMapping>()`; no guessed
byte discount or compatibility fields replace the removed columns.

Two internal tests asserted those private columns. Remove only the four obsolete assertions;
retain their final output, shared backing, exact text, tangent and later-primitive assertions.
Do not add a test that restates the new private representation.

`NodeSceneEditProfilePlan::try_new` establishes and retains `output_layout` from its immutable
source before materialization. Selected graph closure then reconstructed that same layout
from the same source tables. Consume `self.output_layout` inside the existing profile relation
method and remove its redundant layout argument and the graph's second count extraction.
Keep actual rewritten metadata membership, source bounds, relation work admission and limits.
No-rewrite profiles still return directly; the existing tests independently compare the saved
layout against actual tables. No source mutation occurs between these two planning points.

Only three production files and two internal test files change. There is no new public API,
cache, retained owner, format policy, numerical behavior, failure priority or publication
mechanism. This applies to selected geometry edits from every format, not OBJ parsing.

## Verification and remaining evidence

Rust 1.95.0 Core/Postprocess all-feature nextest passes **1,078 tests, six existing skips**,
run `71149e6d-0561-4a9e-a180-0a18823ea0ed`. Strict all-target/all-feature Clippy for both crates,
workspace fmt and diff checks pass. This includes selected Normal/Tangent edits, metadata
rewrites, failed-edit preservation, cancellation/budget frontiers and Space consumers of the
same profile plan. No broader source or archive qualification is claimed.

The [ordinary first-use study](2026-11-15-ordinary-first-use-cost.md) remains a diagnostic of
the preceding qualified binary. Its page interventions and process counters do not price
these two deletions. No latency reduction, new full 110-path result or RSS improvement is
claimed for this cleanup. The [last complete comparison](2026-11-15-primitive-local-attributes.md)
still has four repeated small-model failures and the original goal remains active.

Machine-local evidence is
`target/review/format-depth-execution/selected-unused-state-20261115-verification.json` and its
four logs. Bounded source reports are
`.git/baozi-review/format-depth-execution/current-obj-prepare-root-20261115.md` and
`current-stl-import-root-20261115.md`. Both readers are completed and closed. A separate
offline symbol/page review supplies no timing samples; any next runtime attribution must
retain its own current-source identity and complete endpoint checks.
