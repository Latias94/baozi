# One Scene authoring submission

`24557777` gives all four built-in formats and the independent format one
submission boundary. `SceneAuthoringBatch::from_nodes` starts from the actual
root declaration and adds only the domains the source supplies. glTF supplies
its assembled domain tables through the same `ParseContext::submit` call.
OBJ and PLY no longer assemble empty spatial or motion tables. The separate
`StaticSceneBuilder` aggregate and `submit_complete` entry point are removed.
Borrowed numerical readers and transferable attribute backing keep their
existing lifetimes. [Format onboarding](../contributing/format-onboarding.md)

Rust 1.95.0 checks all workspace targets and features on the initial migration.
On the committed form, nextest passes all 60 targeted Import tests and eight
independent-format tests. These include cancellation at the actual Validate
boundary, `DraftBuilt` evidence, source-specific numerical rejection and
nested resource ownership. The 3,114-test workspace result on `9142adee`
separately covers exact capacity for fixed Scene tables, including the
4,097-facet STL that fits a 204,800 B cap after that repair.
[Binary STL capacity regression](../../crates/baozi-format-stl/tests/binary.rs)

## Same-host comparison

The Rust 1.95.0 O3, ThinLTO, one-codegen-unit worker for `24557777` has SHA-256
`e803c81cfef1957607f0fc22b385fef5a250b77c31dd0ee1daa990a2e3c1596f`.
Both 14-case, 110-path rounds use the original metrics, model and precision
checks. Each engine retains 20 fresh processes per path after three warmups.
The F32 and F64 Assimp controls use 6.0.6 at
`a79ff6bbce54d3e01186a918dc6374ed55317426`. All checks pass. Baozi is faster on
71 paths and within 1.2× on 80 paths in each round. Three paths are above 3×
in the first round and six in the second. The first three rows exceed it in
both rounds. Times are median microseconds, round one / round two.
[All 220 medians and IQRs](2026-11-22-one-scene-authoring-submission-lanes.csv)

| Path | Baozi | Assimp | Ratio |
| --- | ---: | ---: | ---: |
| OBJ1 file Prepare | 22.8745 / 21.0620 | 4.8130 / 4.6455 | 4.753 / 4.534 |
| OBJ1 memory Prepare | 24.8750 / 23.0630 | 4.9995 / 4.7915 | 4.976 / 4.813 |
| STL1 memory Extract | 1.8125 / 1.5415 | 0.5415 / 0.4795 | 3.347 / 3.215 |
| STL1 memory Import | 45.4375 / 47.4375 | 16.0205 / 14.1665 | 2.836 / 3.349 |
| STL1 file Extract | 1.7500 / 1.8125 | 0.6250 / 0.5840 | 2.800 / 3.104 |
| F64 PLY file Extract | 1.6040 / 1.6875 | 0.6875 / 0.5420 | 2.333 / 3.113 |
| Grid128 memory Pipeline | 10,197.8750 / 10,081.3960 | 8,600.8540 / 8,523.9165 | 1.186 / 1.183 |
| GLB32 memory Import | 247.2290 / 224.5415 | 158.2295 / 148.8130 | 1.562 / 1.509 |
| OBJ16384 memory Extract | 41.9375 / 42.3540 | 176.2500 / 174.3960 | 0.238 / 0.243 |

The same Darwin `/usr/bin/time -l` method keeps three fresh retained Pipeline
children per engine and case. These medians describe whole-process RSS.

| Case | Baozi bytes | Assimp bytes | Ratio |
| --- | ---: | ---: | ---: |
| OBJ16384 | 12,468,224 | 26,886,144 | 0.464 |
| OBJ Grid128 | 29,097,984 | 38,092,800 | 0.764 |
| GLB32 | 4,784,128 | 3,014,656 | 1.587 |
| F64 PLY neighbors | 3,751,936 | 4,489,216 | 0.836 |
| STL1024 | 3,784,704 | 2,834,432 | 1.335 |

The timing comparison covers the new authoring source. The previous
matching traces locate the small STL Import cost in the first execution of
the session and Scene builders. The owned Extract comparison has similar
instruction counts in both engines, with one additional code page mapped by
Baozi on the earlier matched samples. OBJ Prepare spends 3,477 instructions
in Baozi's normal generator versus 4,343 in Assimp's. It also builds the
replacement field and preserves the original Scene through terminal acceptance.
The timing criterion remains open on the observed endpoints.
[Import and Prepare traces](2026-11-22-render-intent-and-field-slots.md#first-use-attribution-on-the-measured-worker)
· [Extract trace](2026-11-20-ply-single-triangle-extraction.md)

The `one-scene-authoring-batch-20261122` receipts under
`target/review/format-depth-execution` retain the source hashes, exact worker,
test runs, individual timing samples and RSS observations. The prior complete
package qualification is associated with `3fb433ad`.
[Archive and consumer evidence](2026-11-22-typed-authoring-admission.md#source-and-package-verification)
