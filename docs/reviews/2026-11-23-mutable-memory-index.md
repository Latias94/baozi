# Mutable memory asset lookup and insertion

`MemoryAssetIo` indexes normalized paths with a standard `HashMap`. New
entries reserve index capacity before insertion. Replacing a value keeps
the existing entry and returns its former `Arc<[u8]>`. Opened resources
retain their original backing across replacement and resolve through the
same authority as the provider. A complete read-only bundle can use
`ImmutableMemoryAssetIo`, which sorts once when it takes ownership of
its entries.

The previous mutable index was a sorted `Vec`. Inserting 10,000 distinct
paths in reverse order moves 49,995,000 entries containing paths and Arc
handles. Assimp 6.0.6 also uses a keyed directory for archive lookup. Its
`ZipArchiveIOSystem` uses an ordered map to implement file listing. Baozi's
mutable memory provider exposes exact lookup and replacement, so its keyed
index uses the standard fallible hash-table reserve API.
[Assimp archive directory](https://github.com/assimp/assimp/blob/a79ff6bbce54d3e01186a918dc6374ed55317426/code/Common/ZipArchiveIOSystem.cpp#L367-L379)

Two Rust 1.95.0 release builds exercise the same public operations on
`0ed9366b` and the index-only patch. Each sample uses a fresh process and
prepares the normalized path keys before timing. Each variant keeps twenty
samples after three warmups, with the variant order reversed in round two.
Times are microseconds for each full group of operations. The open clock
includes verifying the path, authority and backing identity of every result.

| Entries and order | Insert, old | Insert, new | Open, old | Open, new |
| --- | ---: | ---: | ---: | ---: |
| 64 forward | 6.313 / 5.521 | 4.750 / 4.230 | 6.063 / 5.459 | 2.480 / 2.958 |
| 1,024 reverse | 322.250 / 311.271 | 65.605 / 59.626 | 110.125 / 105.042 | 39.938 / 37.041 |
| 10,000 forward | 1,040.396 / 980.375 | 543.000 / 531.208 | 1,446.313 / 1,403.354 | 418.667 / 402.313 |
| 10,000 reverse | 30,182.792 / 30,135.500 | 531.563 / 529.646 | 1,432.937 / 1,448.375 | 404.438 / 403.709 |

These measurements cover the mutable provider outside model decoding and
Scene construction. IO passes 32 tests and strict Clippy. The Import
authority, source scope and root entry suites pass 23 tests. The probes
also check exact Arc identity before and after replacing an opened path.
Machine-local `mutable-memory-index-20261123-comparison.json` retains all
samples, quartiles and the source and executable hashes.
