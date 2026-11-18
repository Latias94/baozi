# Retry interrupted reads in the original acquisition loop

The shared snapshot reader now retries `AssetReadErrorKind::Interrupted` on the
same opened primary or dependency stream. The existing loop polls control and
admits each backend call. Unused byte admission carries into the retry. Other
read failures retain their existing typed cause and destruction path.

## Cause and reference behavior

The blanket `AssetReader` implementation accepts ordinary `std::io::Read`
implementations and preserves `ErrorKind::Interrupted`. `OpenedAsset` leaves
the stream active and reports no consumed bytes for that error. Previously,
`read_asset_snapshot` immediately propagated the error, terminating primary
acquisition or sending a dependency into its ordinary failure handling.

Rust 1.95's installed [Read contract](https://doc.rust-lang.org/1.95.0/std/io/trait.Read.html#tymethod.read)
explicitly describes Interrupted as nonfatal and calls for retry. Assimp's
`IOStream` does not expose this Rust error category; this behavior belongs to
the shared Rust acquisition owner. There is no reason to make every format
adapter implement it.

The correction handles only Interrupted after the existing completed-call and
observed-byte accounting. Continuing the original loop reuses its outstanding
byte allowance, cancellation poll, work admission and same opened object.
There is no new retry policy, reopened stream, backoff, hidden unbounded reader
loop or change to terminal-cause precedence.

## Executed regression and affected checks

Two new tests in the existing `scope` module use a real `Read` implementation:

- An interrupt before the first byte or between payload and EOF resumes the
  same stream for both primary and dependency acquisition. Each completed
  backend call consumes work; attempts do not readmit unused byte credit.
- Cancellation and a one-call work allowance each prevent the retry from
  reaching the backend. Consumed bytes remain zero, completed work remains
  one, and storage returns to its original live baseline.

Both tests compile and fail before the correction. The success case reports
`AssetRead(AssetReadError { kind: Interrupted })`; the retry-control case
incorrectly returns before its next control/admission boundary. Both pass
after the shared-loop correction. The existing InvalidData/panic fixture is
renamed from Interrupted to Failing; its distinct prefix assertions remain.

Rust 1.95 all-feature Import nextest passes all 487 tests across 25 binaries.
Strict Import all-target/all-feature Clippy, workspace formatting and diff
checks pass. Machine-local `asset-interrupted-retry-20261118-*` retains the
original red run and separate green/complete affected verification.

This is a shared IO correctness repair, with no ordinary latency improvement
claim for the retry itself. The preceding complete workspace/package/full110/RSS
qualification belongs to `c00b1615`. The user's independently owned library
review is unchanged.

The subsequent [shared acquisition qualification](2026-11-18-shared-acquisition.md)
now verifies combined runtime `ab1927b8`, including this repair, all actual
packages, both original110 rounds and five RSS cases. Its remaining timing
failures keep the original goal active.
