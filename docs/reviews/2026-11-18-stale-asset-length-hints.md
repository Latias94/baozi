# Reserve opened snapshots from exact lengths or actual reads

The shared primary/dependency snapshot reader no longer reserves a whole
buffer from an advisory length hint. Exact lengths retain their admitted
initial allocation. Hint and unknown lengths grow the same metered vector
from bytes actually returned by the reader.

`AssetLength::Hint` is explicitly a possibly stale observation. Previously,
capacity planning capped it by asset limits but then tried to reserve that
entire amount under the live-memory budget before reading. A large hint could
therefore prevent acquisition of a small resource that fits the budget.

Extending the existing snapshot-lifetime regression reproduces this failure:
the 16-byte `metered snapshot` succeeds with an exact or absent length under a
1 MiB live budget, while a 2 MiB hint returns the original typed
`Ledger(LimitExceeded { class: Live, dimension: PrimaryBytes,
value: 2097152, limit: 1048576 })`. The red run is preserved before the fix.

Use only the exact length for initial capacity. Its original byte admission
and effective-limit checks already precede allocation, so the capacity-only
aggregate query and hint clamping disappear. The existing read loop owns
incremental growth, physical capacity admission, hard byte limits, progress,
Interrupted retries and cancellation. No speculative reservation is attempted
and then cleared; first-cause handling is unchanged.

The strengthened test passes in all three metadata modes, retains the original
payload and actual live-capacity assertion, and returns storage to its baseline
after drop. All 487 all-feature Import tests and strict all-target/all-feature
Import Clippy pass with Rust 1.95. Formatting and diff checks pass.
`asset-stale-hint-20261118-*` under the machine-local review directory retains
the red run and affected verification.

This is a shared acquisition correction. File backends use hints, so large
file Import/Pipeline lanes still need ordinary measurement: incremental growth
can trade initial reservation size for later allocations and copies. There is
no latency or RSS improvement claim, and no new full110/archive qualification.
The last complete campaign remains associated with `c00b1615`; the original
goal and integrated qualification remain open.
