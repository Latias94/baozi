# Share immutable fields without an execution service

Sharing an existing immutable field now clones its ordinary Arc directly. Remove
`StoreOutputStorage::share_storage` and migrate all eleven production and eleven
test-only callers. No latency improvement or equivalence is established: the two
ordinary 32-path comparisons have zero qualifying gains and zero qualifying
regressions. The simplification removes a control responsibility from an operation
that allocates, charges and writes nothing.

## Actual responsibility and cancellation

The removed method only checkpoints and calls the already available
`SharedOutputStorage::share`. It does not create an owner, reserve bytes, consume
work or qualify values. Selected and space geometry writers already place repeated
aliases next to real descriptor or primitive-row actions. A bounded row tail has
at most three aliases. Actual new-storage factory entries, weighted actions,
successful execution exit and consuming completion retain their checks. The same
original execution retains its 256 conservative control-cost limit.

Cancellation can be observed later than an individual Arc clone. This deliberately
changes callback counts, work prefixes and cancellation-versus-semantic/ledger
races before the next required poll. First-observed-trusted-cause precedence,
terminal cancellation, zero publication after rejection, source identity and
failed-edit preservation remain. No replacement alias poll, new control mode,
compatibility method, dependency or numerical work unit is introduced; v35 work
counts remain unchanged. The existing zero-budget alias test now uses a literal
zero work ceiling and still checks pointer identity, no new bytes/work and
last-owner destruction.

The new real bulk-retention regression places 257 unchanged primitive rows before
two changed suffix rows. After region and directory entry checks, it completes
exactly 256 attempted/consumed row actions and observes cancellation before the
next admission. Private allocations fully release; original backing and signed
zero bits remain; consuming finish returns no output and never calls generation
admission. It exercises the actual repeated-alias loop without a mock executor.

## Behavior qualification

All 936 frozen qualification inputs remain identical throughout the checks and
ordinary collection. Workspace nextest passes 2,890 with six existing skips;
29 doctests, strict workspace all-target/all-feature Clippy and fmt pass.
Independent Assets passes 145 with one existing skip, and Scene passes ten,
including the external format. The first new-test compilation rejects a temporary
attribute-view borrow with E0716. Binding that view in the test fixes it; the
focused regression then passes before the complete checks. No production failure
or cancellation rule is changed to satisfy the fixture.

The eight worker-owned source files and Main's new regression are reviewed
directly. The bounded control-duty audit precedes implementation; its author and
the separate next-interface reader are closed before timing. Only Main runs the
serial toolchain and collectors. No package, RSS or complete 110-path result is
claimed for this source. The preceding
[complete qualification](2026-11-16-selection-row-integrated.md) remains associated
with runtime `4293c8ac`, not silently reassigned to this refactor.

## Two ordinary source comparisons

Reference is the normal linker-signed `c1d30395` executable from `4293c8ac`.
Candidate is normal SHA-256
`e47543af46f1d5dbee1f9d6de6c750fde44db744c099e76b67ba2782c5869731`,
5,504,800 bytes. Both use Rust 1.95.0, O3/ThinLTO/CGU1/System/unwind, the original
corpus, clocks, fields, normal policy, billion-unit allowance and Assimp 6.0.6
F32/F64 controls. Each source/round retains twenty fresh children per engine/path
after three excluded warmups. Reverse source-campaign order in round two. No
agents, toolchains, native recorder or competing collector run during timing.
All four reports and their original semantic/precision oracles pass.

| Memory endpoint | Reference us R1 / R2 | Candidate us R1 / R2 | Candidate's Assimp us R1 / R2 |
| --- | ---: | ---: | ---: |
| OBJ1 Prepare | 32.2500 / 35.0625 | 31.6460 / 31.7710 | 5.3755 / 5.3330 |
| STL1 Import | 69.0625 / 79.8330 | 80.0205 / 85.8750 | 16.3335 / 15.6040 |
| GLB32 Extract | 6.7290 / 6.6040 | 5.3750 / 5.6250 | 7.5415 / 7.7915 |
| Grid128 Pipeline | 10,215.4585 / 10,164.0415 | 10,140.2085 / 10,230.5620 | 8,453.6455 / 8,593.5620 |

The [64-row export](2026-11-16-plain-storage-shares.csv) preserves both sources'
absolute medians/IQRs, contemporaneous controls and all deltas. The prospective
screen requires a repeated absolute change of at least 1 us exceeding both source
IQRs. No path meets it in either direction. OBJ1 Prepare differences are smaller
than both IQRs; GLB32 Extract does not meet the repeated rule and its code is
unchanged. STL1 Import medians rise but remain within both source IQRs. These
observations establish neither equal performance nor a principal latency repair.
Retain the independently justified interface deletion with those limits explicit.
The parent goal and its original timing requirements remain active.

Local `plain-storage-shares-20261116-*` retains the decision made before collection,
source freezes, first red/focused green, complete checks, normal build manifest,
four reports/raw children and verified comparison summary. The bounded source-duty
report is `.git/baozi-review/format-depth-execution/share-existing-storage-control-20261116.md`.
