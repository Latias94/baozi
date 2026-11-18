# Apply the selected format's raw cap to verified primary bytes

Selected-format admission now narrows PrimaryBytes' consumed limit to the
effective raw-byte cap after acquisition reaches EOF. The original request's
attempted limit remains in force. Other text dimensions retain their existing
policy tightening.

The previous selection path applied the smaller raw cap to both attempted and
consumed bytes. Unknown-length acquisition admits a bounded allowance before
each read; a short read and EOF can leave credit unused. A 32-byte primary
with an accurate Hint therefore failed a 1,024-byte selected cap because its
historical attempted count was 16,384. Exact metadata admitted only 32 bytes
and accepted the same input. Selection was testing acquisition headroom rather
than the format's actual input length.

The regression uses the existing public text-profile extension and AssetIo
fixture. It exercises 32, 1,024 and 1,025 bytes with Exact, Hint and unknown
lengths. Before the correction, the Hint(32) case fails at SelectionCompleted
with typed Attempted PrimaryBytes 16,384 / 1,024. Afterward, below/equal inputs
reach the parser and retain the actual resource length; all three over-cap
inputs reject before parsing with Consumed PrimaryBytes 1,025 / 1,024. The
original request cap and frozen parser limits remain distinct and asserted.

No attempted count is refunded or rewritten. The same original ledger
intersects the new consumed bound with its existing policy, preserving the
request's attempted upper bound and live capacity. The existing direct-byte
over-profile test now expects the consumed cause because EOF is already known.
Original caller-budget and backend hard-cap refusals retain their earlier
acquisition behavior.

The first new fixture compile incorrectly constructs the external non-exhaustive
ResourceLimits type; that E0639 receipt remains separate from the subsequent
executed behavioral red run. Using its existing Default-plus-field-update
pattern allows the actual reproduction above. No production conclusion is
drawn from the compile failure.

All 488 all-feature Import tests across 25 binaries pass with Rust 1.95,
including the new nine-case public regression and existing original request
and backend limits. Strict all-target/all-feature Import Clippy, formatting
and diff checks pass. The original red and final affected verification remain
in the machine-local `selected-raw-cap-20261118-*` receipts. This is a shared
public-extension admission repair, not a new format or an ordinary latency
claim. Assimp has no equivalent typed Rust acquisition-credit policy to copy;
the cap belongs to actual input bytes rather than backend metadata. The user
review file remains independently owned and unchanged. The parent goal stays
active until its complete integrated requirements and measurements pass.

The subsequent [shared acquisition qualification](2026-11-18-shared-acquisition.md)
verifies this committed source together with the other two IO corrections:
workspace 2,949/six skips, 29 docs, strict checks, consumers, actual packages,
both full110 rounds and five RSS cases. Ten/twelve current timing paths exceed
3x, so the parent goal remains active.
