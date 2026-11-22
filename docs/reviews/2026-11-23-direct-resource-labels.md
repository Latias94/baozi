# Direct admission for acquired resource labels

The default resolver stays within the declaring file's authority. The
dependency cache already identifies each acquired snapshot by authority and
normalized path. The first registration stores its Scene resource ID on
that snapshot. Other requests for the same qualified path reuse the ID.
Distinct normalized paths retain their spelling when they qualify as
labels. The reserved `session/resource/` prefix keeps generated labels
unique. This removes a second pairwise label scan from the default route.

Custom resolvers can provide distinct snapshots with the same normalized
path. The integration control publishes different image bytes under two
different resource labels, including when the dependencies use the same
logical path as the primary in other authority domains. Both dependency
snapshots and their Scene images retain their own bytes. The nested and
repeated-registration controls continue through the default resolver.
[Authority test](../../crates/baozi-import/tests/authority_cache_contract.rs) ·
[Registration tests](../../crates/baozi-import/tests/acquired_resources.rs)

The retained label uses an exact-size reservation beside its actual
string. The generic opaque backend allowance and its public token are
removed. Format authors use the existing metered typed storage. The
glTF adapter already hands its external image requests to the same
resource owner. [Image string budget](2026-11-23-image-resource-string-budget.md)

Two release rounds compare `cfd944d1` and `75201171` through the public
glTF importer and memory asset provider. Inputs share one embedded F32
triangle and bind each primitive to a different external image path.
Paths and PNG backing are supplied before the clock. Twenty fresh
processes remain per case and variant after three warmups. The variant
order reverses for round two. Every process checks the declared counts,
path labels, image bytes and all triangle indices.

| External paths | Import before, ms | Import after, ms | Attempted work before | Attempted work after | Peak live bytes before / after |
| --- | ---: | ---: | ---: | ---: | ---: |
| 32 | 0.3776 / 0.3814 | 0.3724 / 0.3705 | 54,101 / 54,107 | 44,675 / 44,658 | 276,313 / 275,865 |
| 128 | 0.9750 / 0.9672 | 0.9210 / 0.9223 | 297,095 / 297,080 | 142,664 / 142,632 | 1,074,265 / 1,072,473 |
| 512 | 3.7825 / 3.7796 | 3.1241 / 3.1085 | 3,029,396 / 3,029,410 | 543,934 / 543,975 | 4,266,073 / 4,258,905 |

At 512 paths the original loop ran 130,816 label comparisons, each
accounted for as nineteen work units. The expected deletion is 2,485,504
units. Hash probing causes small differences among samples in each build.
Exact label capacity independently accounts for 7,168 B of peak reduction.
Both latency changes for 512 paths exceed the individual interquartile
ranges. The 32- and 128-path medians describe the same scaling control.

All 237 Import library tests, 91 focused public tests and strict Import
Clippy pass. Raw samples, quartiles, input fixtures and executable identities
use the `direct-resource-labels-20261123` prefix under the local target.
