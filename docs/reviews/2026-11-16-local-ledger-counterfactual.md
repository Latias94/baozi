# Local ledger ownership counterfactual

Replacing the invocation ledger's shared synchronization with checked local
ownership does not produce a qualifying repeated improvement in two reversed
32-path comparisons. There are zero qualifying gains and zero qualifying
regressions. This is not an equivalence result or proof that synchronization is
free. It does not justify a wider Import ownership migration as a repair of the
remaining first-call gap. The diagnostic is retired; no runtime change is kept.

## Question and capability trade

The current execution region is already local. Final Scene and postprocess
publication already detach ordinary immutable owners. Final Import reports and
errors still transitively contain ledger-bearing reservations, and the public
owned parser-error transport permits early escape. A narrow production pointer
substitution would lose required final-result thread capabilities. The bounded
necessity audit therefore admitted no complete production candidate.

Before designing that wider migration, this experiment prices local ledger
ownership in an isolated source copy. Four Operation files replace the original
`Arc<Mutex<Option<LedgerState<D>>>>` edges with `Rc<RefCell<...>>`, including the
matching weak edges and erased storage-attribution owner. The same ledger,
positioned arithmetic, budget/work/control checks, allocation admission and
physical release paths remain. `RefCell` retains checked borrowing. Atomic
ledger identity allocation, shared cancellation, registration health and
immutable final output sharing remain unchanged. No dependency or unsafe code
is added.

The diagnostic deliberately loses `Send + Sync` for pending and final Import
owners and the old shared unwind guarantees. A conflicting mutable borrow now
panics rather than waiting for a mutex. Existing concurrent tests are not
adapted or disabled; this candidate does not claim full test, trait, package or
production qualification. Its successful single-thread consumer build and
original model oracles cannot close those capability losses. It must never be
retained as a production implementation.

## Same-path construction and measurements

Runtime reference is `c5d79448a9ed1df7100fd63dfe6cfa1ddcc03574`, documentation
HEAD `afc1660a6eabd1025287a5f47e5857723c62a72e`. Freeze 1,011 copied inputs and
build both executables from the same absolute isolated source path, reusing
the root target directory. Both normal release builds succeed with Rust 1.95.0,
O3, ThinLTO, one codegen unit, System allocator and unwind. The four-file
counterfactual is the only source difference.

| Diagnostic executable | SHA-256 | Bytes |
| --- | --- | ---: |
| Unchanged reference | `1602a4093ff0f1ffb674164995000e5898080ae926b09bc65c8d76f64d1e7885` | 5,525,408 |
| Local ledger candidate | `e4f986761a2ed7b315668abbe048989e3a286a0bbc4fcdd15ebb31dd154535a5` | 5,467,040 |

These identities are diagnostic controls, not the qualified production
executable `2394d0a5...`. Smaller file size does not establish a smaller
executed footprint or lower latency. No native trace is collected here.

Restore exactly the four isolated files to their frozen reference bytes before
collection. Verify all 1,011 isolated inputs and all 937 production
qualification inputs, and repeat those checks around collection. The main
worktree stays clean. All agents, builds, tests and native recorders end before
the four collectors run serially.

Use eight original cases, Import/Prepare/Extract/Pipeline, memory input, for 32
paths per collection. Run reference then candidate, followed by candidate then
reference. Each original endpoint retains twenty fresh children per engine
after three excluded warmups, engine alternation, original clocks, analytic
and precision oracles, fields, normal policy and billion-unit work allowance.
Assimp remains 6.0.6 at `a79ff6bbce54d3e01186a918dc6374ed55317426`, with the
original F32/F64 controls. All four collections complete and all original
oracles pass. Neither diagnostic result replaces current complete 110-path,
RSS or package qualification.

## Absolute values and decision

The [64-row export](2026-11-16-local-ledger-counterfactual.csv) includes every
source pair's medians, IQRs and same-collection Assimp values. Selected memory
medians follow, in microseconds; pairs denote rounds one and two.

| Endpoint | Reference us R1 / R2 | Local ledger us R1 / R2 | Local ledger collection's Assimp us R1 / R2 |
| --- | ---: | ---: | ---: |
| OBJ1 Import | 133.7500 / 136.9375 | 125.3750 / 120.3755 | 828.2500 / 811.8960 |
| OBJ1 Prepare | 35.6040 / 35.4580 | 34.3955 / 35.8535 | 5.4165 / 5.3125 |
| STL1 Import | 69.4580 / 63.2290 | 59.4370 / 66.0420 | 15.4375 / 15.0210 |
| GLB32 Import | 322.5420 / 305.3955 | 323.8755 / 311.6250 | 159.7500 / 168.8540 |
| Grid128 Pipeline | 10,493.3540 / 10,516.2290 | 10,435.8335 / 10,209.4165 | 8,741.4375 / 8,628.3540 |
| OBJ16384 Import | 2,433.3750 / 2,396.6245 | 2,442.8545 / 2,437.4170 | 2,535.4375 / 2,499.5835 |

Before measurement the practical screen required the same direction in both
rounds, at least one microsecond, and a difference greater than both source
IQRs in each round. No path passes that screen in either direction. In
particular STL1 Import changes direction. Its reference IQRs are
20.08375/24.22950 us and candidate IQRs 19.64625/20.55200 us. OBJ1 Prepare also
changes direction; its corresponding IQRs are 9.91725/8.58400 us and
11.06225/10.23975 us. Nominal OBJ1 Import reductions remain within those
paths' large IQRs. IQR is a descriptive spread, not a confidence interval;
these observations do not establish equivalence or absence of a smaller cost.

Retire this local-only diagnostic route. Do not implement final evidence
detachment, a new release queue, a mirrored account or another local pointer
variant on the strength of this result. A separately justified API ownership
redesign would need its own product reason and complete final-result
capabilities. The existing native first-use observations and remaining
distributed construction/edit responsibilities retain their separate evidence;
this experiment does not assign latency to them.

Production remains c5d79448 with its
[complete qualification](2026-11-16-direct-node-qualification.md): three repeated
paths above 3x and forty above 1.2x. The parent goal remains active and unmet.
No source change, package upload, push or PR occurs. Machine-local
`local-ledger-counterfactual-20261116-*` retains exact source inputs, the
four-file patch, build receipts, restoration verification, raw observations,
paired summary and decision.
