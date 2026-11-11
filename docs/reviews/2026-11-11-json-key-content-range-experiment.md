# Reject derived JSON key content endpoints after ordinary comparison

KTD57 is rejected. Removing two redundant fields is statically correct and shrinks actual sort
records, but two ordinary 55-memory-lane comparisons produce zero repeated gains and three
repeated OBJ extraction regressions beyond both endpoint IQRs. The single owned isolated file
is restored and all 1,666 accepted hashes match. Main runtime remains `f3bc310`; its complete
41/41 repeated timing breaches and the active goal remain open.

## Candidate and evidence for trying it

The [current-source locating capture](2026-11-11-post-key-import-attribution.md) prices the actual
JSON key sort at 7.021 us for GLB1 and 30.812 us for GLB32. Both spans include required comparison,
admission, polling and movement. They do not price the two fields or forecast that full saving.
Unlike an unpriced decoder rewrite, a single private-file contrast can answer the remaining
field-movement question directly.

`JsonKey` removes `content_start` and `content_end`. Its one constructor copies the already
admitted quoted raw range from `scan_string(true, ...)`. Duplicate equality instead derives
the original intervals with `raw_start + 1` and `raw_end - 1`. Successful scanning consumes both
quotes with checked bounds, including for an empty key; those arithmetic operations cannot
overflow or underflow on a reachable comparison. `ScannedString` and source-member recognition
keep their existing content endpoints. SHA partitioning, authoritative decoded equality,
comparator/group/pair order, quoted diagnostics, GLB bases and every work/control action remain.
No scan, comparison, allocation count, cache, schema check or decoding pass is deleted.

Actual-capacity metering uses the smaller compiler-derived record size. A lower byte-budget
threshold is not preserved artificially. Existing glTF all-feature nextest passes 555 tests,
strict all-target/all-feature Clippy and workspace fmt pass, and independent static review finds
zero P1/P2 issues or material testing gaps. No new test matrix is added.

## Actual linked result

Both workers build from the same absolute source path, Rust 1.95, O3, ThinLTO, one codegen unit,
System and unwind behavior. All 1,666 input hashes are checked around the build. The normalized
parser's actual call reaches the changed heapsort body in each worker. Its stride changes from
72 to 56 bytes and its swap instructions load/store fewer fields.

| Linked metric | Reference | Candidate |
| --- | ---: | ---: |
| `__text` bytes | 5,173,300 | 5,173,280 |
| Actual key heapsort body bytes | 1,056 | 1,040 |
| Scanner body bytes | 12,524 | 12,500 |
| Normalized-parser body bytes | 38,680 | 38,700 |

The normalized parser grows twenty bytes while total instructions shrink twenty. These actual
changes establish that the field deletion reaches the ordinary binary; they establish no latency,
stack or RSS gain.

## Ordinary result and cleanup

Each round covers every existing memory endpoint, with three discarded fresh warmups and twenty
alternating Baozi/Assimp pairs per lane. Campaign order reverses in round two. All retained children
pass the maintained semantic, precision and output checks. No Cargo, tests, sampler or second
measurement runs concurrently. The [complete export](2026-11-11-json-key-content-range-lanes.csv)
preserves all fifty-five lane comparisons and both engine ratios.

A repeated change must have the same direction beyond both endpoint IQRs in both rounds. There
are zero repeated gains, including the target glTF imports. All three repeated regressions are
OBJ extraction. Values are median microseconds (IQR):

| Case | Reference R1 | Candidate R1 | Reference R2 | Candidate R2 |
| --- | ---: | ---: | ---: | ---: |
| OBJ1,024 | 21.209 (0.812) | 22.750 (1.115) | 21.333 (0.969) | 22.562 (0.927) |
| OBJ16,384 | 315.334 (9.105) | 343.271 (16.793) | 321.667 (5.895) | 341.812 (15.030) |
| grid128 | 911.230 (20.886) | 986.500 (41.427) | 915.250 (34.906) | 1013.437 (56.249) |

These observations establish the retention decision, not a causal explanation for an unrelated
format's extraction change. With no target gain, further locating instrumentation, complete
workspace/package/RSS qualification or an additional ordinary confirmation cannot change keep
versus reject. The candidate is not integrated merely because its source has fewer fields.

Reference SHA-256 is
`f050d39aae036ebd473afe1ba4c75e7a6f1f371995ae7714042c4194555686e8`;
candidate is `4057e2a383a761066c531eab0c0cef3f25bcf73a903b3dbcc1c2978cdbc16b86`.
Exact patch SHA-256 is `5542e44fdc4b6e37ee34ea6fc0bdc3d30e8fec8793e7704f6d67e98a52af8d34`.
Saved baseline, candidate source, build/input manifests, linked assembly, tests, raw observations
and rejection/cleanup receipt remain under
`target/review/format-depth-execution/json-key-content-range-*`. The independent review is
`.git/baozi-review/format-depth-execution/json-key-content-range-review.md`; that agent is closed.
The rejected source is archived before restoring its one owned isolated path byte for byte.
