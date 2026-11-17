# Text locations retain their actual issuing session

Text locations now borrow the existing issuing session identity instead of
carrying only a lifetime marker. The receiving diagnostic service uses its
existing session check before interpreting the location as primary-source
coordinates. This repairs the advertised parse-scope ownership without a new
identity allocation, nonce, backend domain, registry or validation framework.
Baozi-owned unpublished contracts remain v1.

## Actual regression

The baseline is runtime `4cf352e0`, documentation HEAD `7c55a29b`. Its private
two-context fixture provides two real independent import owners and parse
contexts. The regression binds identical path and full input slice, derives a
location through the actual public text-line methods in A, verifies A can emit
it, then gives the same value to B's actual public diagnostic consumer.

With only that regression added, Rust1.95 nextest compiles and runs the test.
It fails at the intended assertion: B accepts A's location. This is an executed
consumer-boundary failure, not a predicted compile error or a synthetic
implementation. The red run returns100 with one test failed; its complete
receipt is `target/review/format-depth-execution/text-location-owner-20261117-red.json`.

The former location retained range, line/column, a primary-source boolean and
`PhantomData<&()>`. Its lifetime constrained storage duration but did not
distinguish these simultaneously live sessions. The consumer substituted B's
primary source after checking the boolean and bounds.

The fixture establishes the producer/consumer failure across real contexts.
An application reaching it solely through nested public import entrypoints has
not been demonstrated; registered Format objects require `'static`. This report
does not describe a demonstrated public-entrypoint security exploit.

## Narrow ownership correction

`TextInputLines` already retains `DependencyOriginIssuer`. Its produced line
now borrows that issuer, and both location constructors forward it. The location
replaces its phantom field with this reference. Nothing new is allocated.

The existing service session check rejects a foreign location before details
callbacks, diagnostic insertion or summary changes. Existing primary-source
classification and range validation follow it. The outer service entry retains
its original control and latched-cause handling.

Copy/Clone remain available. Equality and hashing use issuer address identity
plus the original coordinate/classification fields. Identical same-session
locations still deduplicate; identical coordinates in different sessions are
distinct. Debug output does not expose the private issuer.

The two new regressions cover actual emission and HashSet consumption with both
start and bounded-range locations. The existing text-source reconstruction test
also verifies that a receiving session's secondary location remains rejected.
All three focused tests pass after the fix. Their positive local emissions,
absence of foreign diagnostic side effects, latched cause and independent-owner
polling remain literal assertions.

## Verification scope

The main session alone runs Cargo and formatting. The implementation worker
runs neither, hands back its four-file source patch, and is closed before
measurement. Its earlier machine-local report remains a test-only checkpoint,
not the final implementation or execution receipt.

The final selected verification is recorded incrementally in
`target/review/format-depth-execution/text-location-owner-20261117-verification.json`
against its source freezes. The three focused tests and **2914 workspace tests**
pass, with six existing skips. Strict workspace all-target/all-feature Clippy,
all **29 doctests**, fmt and diff checks pass.

The parent adds two plain README sentences while the workspace run is compiling.
That successful test run is followed by a failed input-stability assertion:
one of945 frozen paths changed. The complete receipt retains this failure.
The other944 paths, including every Rust/Cargo/lock input, remain unchanged.
Capture the final README in a separately named final freeze, then run the
remaining strict/docs/fmt checks against those stable945 inputs. Do not rerun
unchanged Rust behavior merely for prose, or claim the original freeze never
drifted. `text-location-owner-20261117-documentation-drift.json` retains both
hashes and the exact two-line diff.

This is a diagnostic-integrity correction, with no claimed latency improvement.
The preceding full110/RSS/archive authority remains attached to its own
`4cf352e0` source until a later current-source qualification.
