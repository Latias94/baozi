# Locate preparation work after sorting and sparse magnitude repairs

The current `ccafc13` checkpoint has no remaining edited-profile sort samples.
Many small named meshes still spend a substantial share in action-management
functions, while one large nonindexed primitive remains dominated by normal
generation. These are separate shapes and separate responsibility questions.

## Current source and capture

Reuse the existing uninstrumented public comparison-loop driver against all
611 frozen current runtime/consumer inputs. Every call creates a new importer,
request and Scene, prepares it under the maintained missing-normal policy,
observes the result and drops the ordinary owners. The private caller does
not reuse a prepared Scene or omit operation services.

Rust 1.95, O3, ThinLTO, one codegen unit, System allocation and unwinding match
the maintained ordinary profile. Diagnostic executable:
`b8e9fcc21c53a331dff43a62b6c06244ba3fe82929842420ea1e6e96a80893a0`.
This is a CPU caller, not an ordinary timing executable.

Six serial children loop complete calls for seven seconds after readiness.
Native `/usr/bin/sample` captures five seconds at 1 ms. Three scene shapes run
in two reversed orders, without concurrent Cargo, tests or other sampling.
All six initial summaries pass the maintained analytic and precision oracle;
later complete calls return successfully. This does not claim per-call full
snapshot equivalence from native samples.

Direct children are subtracted from each node to obtain exclusive samples.
Every exclusive count is nonnegative. Only ancestry containing the actual
maintained `comparison::prepare_scene` enters the denominator. Regions below
partition those same preparation samples. Percentages are round one / two.

| Preparation region | OBJ1 | Nonindexed GLB1024 faces | GLB256 named meshes |
| --- | ---: | ---: | ---: |
| Preparation samples | 285 / 281 | 1105 / 1075 | 679 / 688 |
| Normal generation | 5.96 / 6.05% | 69.95 / 73.12% | 16.79 / 16.57% |
| Profile edit | 1.05 / 0.71% | 0.09 / 0.09% | 14.43 / 14.10% |
| Geometry edit | 17.54 / 12.46% | 23.17 / 18.88% | 28.57 / 28.34% |
| Other edit construction | 32.98 / 31.67% | 2.17 / 3.07% | 18.85 / 19.91% |
| Other preparation | 42.46 / 49.11% | 4.62 / 4.84% | 21.35 / 21.08% |

The [six-row export](2026-11-14-preparation-action-residual.csv) preserves
counts, rather than treating rounded percentages as new measurements.
Edited-profile sort self/subtree counts are zero in every child. The
previous profile-order repair is already implemented; its old sort cost is
not an unimplemented opportunity.

## Action-management attribution

Named `StoreActionExecution::begin_action` and `complete_action` self samples
total 204/679 and 210/688 in the many-mesh case, or 30.04/30.52%.
These samples overlap the region table and must not be added to its columns.
Grouping each such node by its nearest visible Core/Postprocess ancestor gives:

| Visible caller | Self samples R1/R2 |
| --- | ---: |
| `retain_edited_profile` | 40 / 42 |
| `ProfileStorage::validate_relations` | 31 / 29 |
| `GeometrySelectionPlan::try_new` | 27 / 25 |
| `scene_edit::build_changed` | 22 / 29 |
| `transaction::selected::plan` | 21 / 23 |
| `prepare::input::prepare` | 20 / 23 |
| selected `Writer::build` | 19 / 15 |

The nearest visible ancestor is a locating aid. Inlining can hide a smaller
source caller; these are not complete source-level work totals or removable
time. In the single-large-primitive case, the same two management functions
have only 31/1105 and 43/1075 self samples. Removing every management call is
neither justified nor an explanation for its normal arithmetic.

Current profile relation source performs one constant-sized resource,
origin-owner/order, or metadata-owner check per action. The next bounded
question is whether actual Copy/row work can use the existing cancellation
frontier in chunks, while keeping the checks and charging the real resulting
actions. No empty charge, quota, LTO, private-error layout, sparse projection
or prewarming experiment follows from these percentages.

## Real profile row counts

A separate diagnostic adds only an entry/exit consumed-work read and one
summary print around actual retained profile-state construction. It observes
three fresh child workflows with the same public caller. The caller reports
five complete fresh import/prepare calls in total: a tiny positive loop interval
can still begin another call when its first elapsed clock reading is zero.
No Scene is reused, all three initial analytic/precision checks pass, and
repeated calls within a child report identical counts.

| Workflow | Rewrites state | Input / kept origins | Input / kept metadata | Actual state-write actions |
| --- | --- | ---: | ---: | ---: |
| OBJ1 | No | Not traversed | Not traversed | 0 |
| Named-mesh GLB32 | Yes | 161 / 161 | 0 / 0 | 322 |
| Named-mesh GLB256 | Yes | 1281 / 1281 | 0 / 0 | 2562 |

The measured action delta exactly equals input-origin mapping plus kept-origin
appending. Metadata-payload rewriting is false in both rewritten cases.
The initial collector incorrectly assumed every workflow rewrites state, then
assumed the tiny positive interval guarantees zero later calls. Both rejected
records remain; corrected observations explicitly record actual call counts and
the no-rewrite branch.

This diagnostic executable is
`b32d078a598b36414e8b722b66559df52c100da5854032b89e8cb72848f82ec3`.
Its elapsed values are ineligible and are not compared with the ordinary
executable or Assimp. Both temporary source additions are removed afterward;
all 611 ordinary runtime/consumer hashes match `ccafc13` exactly.
`profile-row-counts-observations3.json` retains raw stdout/stderr and actual
consumed-work deltas.

The next implementation target is now the origin-row writer, whose separate
mapping and append actions execute 2562 times in the observed 256-mesh
operation. Metadata descriptor batching has no work to remove in these cases.
Owner remapping may use bounded partition searches, so a safe origin batch must
account for their cost instead of treating every descriptor as a trivial
32-row Copy. Existing bounded execution can own the same ordered mapping,
membership and capacity checks plus actual writes. Final relation checks stay
in place; their granularity is a separate candidate. No batching implementation
or new timing gain is established by this diagnostic.

Machine-local `sparse-magnitude-residual-*` preserves the source/binary
association, six raw native captures, initial observations and completions,
exclusive-region summary and action-caller attribution. These warmed CPU
observations do not price cold elapsed time or establish a new speedup.
