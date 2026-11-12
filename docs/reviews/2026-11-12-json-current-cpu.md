# Attribute current declaration-heavy glTF imports

After rejecting the standalone member-tag candidate, profile accepted runtime
`635b94a` at report-only HEAD `b20a97f`. The latest paired ordinary import
reference medians are 5,734.021 / 5,769.875 us for Shared1024 and
4,735.708 / 4,682.104 us for Unique256. Their remaining gap requires a larger
change than the rejected field equality and SHA input-buffering variants.

Build a standalone public `ImportPlan::read_bytes` caller using Rust 1.95.0,
O3, ThinLTO, one codegen unit, System allocation, unwind and line tables. Each
fresh process imports and drops for seven seconds. After its first successful
import, collect five seconds of native macOS samples at 1 ms. Run Shared1024,
Unique256, Unique256, Shared1024 serially. There is no concurrent Cargo, test or
other collector. The four successful loops complete 1,197, 1,514, 1,520 and
1,252 imports and drops. These are attribution observations, not latency
qualification or Assimp comparisons.

All exclusive leaves, including small leaves omitted from the native summary,
sum exactly to each call-graph root. Assign shared JSON scalar helpers under
the typed decoder to that decoder, rather than automatically to syntax.

| Exclusive region | Shared1024 R1 | Shared1024 R2 | Unique256 R1 | Unique256 R2 |
| --- | ---: | ---: | ---: | ---: |
| Sample root count | 3,477 | 3,701 | 3,743 | 3,752 |
| JSON syntax ancestry | 15.99% | 14.16% | 33.02% | 33.05% |
| Typed decoder ancestry | 6.04% | 7.48% | 19.80% | 19.72% |
| Core ancestry | 22.66% | 22.72% | 12.24% | 11.91% |
| Other format ancestry | 51.05% | 50.99% | 32.57% | 31.66% |
| Host and other | 4.26% | 4.65% | 2.38% | 3.65% |

The following are overlapping views of those same exclusive leaves, not extra
regions to add to the table:

- Direct parser charge, poll and service leaves total 23.78% / 23.40% for
  Shared1024 and 24.47% / 24.36% for Unique256. These calls serve several real
  stages; their entire share is not removable overhead.
- Unique256's `Decoder::field` self work is 4.68% / 4.74%; direct parser service
  leaves under that nearest visible format caller add 3.98% / 4.18%. The scalar
  helper under visible `field` calls adds another 107 / 105 samples. Shared
  helpers, inlining and distinct call paths limit exact function ownership.
- SHA256 compression under the JSON scanner is only 0.92% / 0.59% for
  Shared1024 and 1.50% / 1.44% for Unique256. Source hashing outside the scanner
  is separate. Replacing the key hash is not the next large opportunity.

The next glTF candidate should remove repeated declaration-object traversal
and its repeated per-candidate service calls together. A native bounded member
projection can gather an object's known fields once and retain the existing
numeric/type/reference checks. Do not retain the rejected standalone tag
representation without a measured combined gain. Admission must continue to
bound actual work; an obsolete lookup transcript need not dictate one host
call per old comparison. Keep dynamic semantic keys, source-site meaning,
raw ranges, duplicate-key correctness and real cancellation/terminal handling.

Raw samples, complete exclusive leaf stacks, exact region/caller counts and the
build receipt are under `target/review/format-depth-execution/current-json-cpu-*`.
The diagnostic executable SHA-256 is
`05eaae3ceed8ff2e22eab8998eeed1379676c06baa43742d908b0bd10d115e5e`.
This profile does not update the last full 110-path or five-RSS qualification,
and the at-most-1.2-times latency goal remains open.
