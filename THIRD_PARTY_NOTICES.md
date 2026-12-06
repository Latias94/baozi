# Third-Party Notices

Baozi-owned clean-room code is licensed as `MIT OR Apache-2.0`. The complete terms are in
`LICENSE-MIT` and `LICENSE-APACHE`.

Each prebuilt CLI archive includes `THIRD_PARTY_LICENSES.txt` with full license and notice
texts for the locked normal dependencies of its Linux x86-64 (glibc or static musl), macOS ARM64,
or Windows x86-64 build. The bundler selects the target-specific Cargo closure, includes SPDX texts
from standard `LICENSES/` directories, and fails if it cannot find a dependency's license text. It does not
include development-only tools, the standalone Bevy integration, or optional dependencies
that are not part of the CLI build.

Add notices here when Baozi includes:

- translated or copied source from another project
- third-party fixtures
- vendored assets
- code with attribution requirements
- crates or native libraries whose license requires bundled notices

## Assimp

Baozi uses Assimp as a local reference and vendors selected test assets from Assimp's
`test/models/` directory at commit `6bf4b3a4f0d1750c4a4cdc5a3dd0fef4ec0a666d`.
The fixtures retain their upstream license notices. The COLLADA folder includes the SCEA Shared
Source License 1.0 and its copyright notice for the applicable assets.
[Fixture inventory](tools/consumers/assets/fixtures/references/README.md) · [Assimp license](tools/consumers/assets/fixtures/references/assimp/LICENSE) · [COLLADA license](tools/consumers/assets/fixtures/references/assimp/test/models/Collada/licence.md)

## Pixar OpenUSD

The development-only OpenUSD oracle uses `pixar-lbs-0.8.usdc`, a binary encoding of Pixar's
[`testUsdSkelBakeSkinning/lbs.usda`](https://github.com/PixarAnimationStudios/OpenUSD/blob/363a7c8da8d1937072a5f0989e91faf72eb1fa76/pxr/usd/usdSkel/testenv/testUsdSkelBakeSkinning/lbs.usda)
at commit `363a7c8da8d1937072a5f0989e91faf72eb1fa76`. The fixture is not part of the published
`baozi-format-usd` crate. It retains its upstream Tomorrow Open Source Technology License 1.0
and notice.
[Fixtures](tools/consumers/assets/fixtures/openusd/) · [License](tools/consumers/assets/fixtures/openusd/OpenUSD-LICENSE.txt) · [Notice](tools/consumers/assets/fixtures/openusd/OpenUSD-NOTICE.txt)

## ufbx

The development-only FBX consumer compares against checked-in numerical results generated with
ufbx at commit `5955c5c0b042ac2dc6f32955ab206aaec0620cfc`. Neither ufbx source nor its upstream Maya
sample files are distributed by Baozi.
[Reference provenance and regeneration](tools/consumers/fbx-conformance/README.md)

## gltf-rs

The former gltf-rs `gltf` and `gltf-json` 1.4.1 decoder used release revision
`0f1e94f5e2307de7336be6d3a65c38c4d34aea08`, originally authored by
David Harvey-Macaulay and the gltf-rs contributors.
Upstream: <https://github.com/gltf-rs/gltf>.

That source is licensed `MIT OR Apache-2.0`; its original
[MIT license](https://github.com/gltf-rs/gltf/blob/0f1e94f5e2307de7336be6d3a65c38c4d34aea08/LICENSE-MIT) and
[Apache-2.0 license](https://github.com/gltf-rs/gltf/blob/0f1e94f5e2307de7336be6d3a65c38c4d34aea08/LICENSE-APACHE)
remain available at the exact upstream source revision. The complete vendor trees and both
maintained package identities were removed when Baozi's owned selected-profile document replaced
them. The gltf-rs 1.4.1 decoder is used by the development-only glTF differential consumer. Historical source
and its original notices remain in repository history; the archived qualification for that older
decoder is not qualification of its replacement.

## encoding_rs

Built-in OBJ/MTL and STL use Henri Sivonen's
[encoding_rs](https://github.com/hsivonen/encoding_rs) for Lenient legacy text decoding. The
optional binary derive uses the same dependency to validate GBK and Shift_JIS fixed strings.
The dependency is distributed under `(Apache-2.0 OR MIT) AND BSD-3-Clause`.
Its package includes `LICENSE-APACHE`, `LICENSE-MIT`, and `LICENSE-WHATWG`, which retains the
WHATWG (Apple, Google, Mozilla, Microsoft) notice for the applicable material.

## bevy_mikktspace

`baozi-postprocess` uses [bevy_mikktspace](https://github.com/bevyengine/bevy_mikktspace)
for MikkTSpace tangent generation. The Rust crate is distributed under
`Zlib AND (MIT OR Apache-2.0)`. Its packaged source retains the zlib notice for the
original MikkTSpace implementation by Morten S. Mikkelsen.

## earcut and glam

Baozi uses `earcut` for polygon triangulation and `glam` for math. Both declare
`MIT OR Apache-2.0`. The `earcut` package also retains the ISC license for Mapbox's
original Earcut code in `LICENSE-ISC`. The `glam` package records additional
third-party attributions in `ATTRIBUTION.md`.

## Objective-C runtime crates

The macOS CLI's normal dependencies include `block2` 0.6.2, `dispatch2` 0.3.1, `objc2` 0.6.5,
and `objc2-encode` 4.1.0. `dispatch2` declares `Zlib OR Apache-2.0 OR MIT` and the others
declare `MIT`. These locked Cargo packages omit their license texts. The checkout retains
one copy of the [licensing notice](scripts/licenses/objc2/LICENSE.md), identical at all four
published source revisions, and the [full MIT text](scripts/licenses/objc2/LICENSE.txt) from
the project's [license history](https://github.com/madsmtm/objc2/blob/757cd841d0293341dbefd9b99d7548dec244ffde/LICENSE.txt).
The [bundler](scripts/bundle_cli_licenses.py) verifies both copies against pinned SHA-256
digests and preserves the upstream source URLs in the CLI bundle without fetching either text.

## musl libc

The `x86_64-unknown-linux-musl` CLI links musl libc statically. Musl libc is distributed under
the MIT license and is copyright © 2005–2020 Rich Felker et al. The license bundler verifies the
pinned SHA-256 of the upstream `COPYRIGHT` and includes the full text in the musl archive's
`THIRD_PARTY_LICENSES.txt`. [musl COPYRIGHT](scripts/licenses/musl/COPYRIGHT)

## Rayon

The optional `parallel` feature uses Rayon for format decoding, image work, and post-processing
on a host-supplied pool.
Rayon and rayon-core ship under `MIT OR Apache-2.0` and include both license texts.
[Rayon](https://github.com/rayon-rs/rayon)

## CLI image codecs

The prebuilt CLI enables the facade's opt-in `image-codec` feature. Its default conversion
leaves texture encodings unchanged. The facade's default features still do not enable
`image-codec`. The following registry packages are added to the locked normal CLI dependency
closure on Linux, macOS, and Windows by enabling the feature.

| Locked crates | Licenses |
| --- | --- |
| `image` 0.25.10, `image-webp` 0.2.4, `png` 0.18.1, `fdeflate` 0.3.7, `quick-error` 2.0.1, `syn` 1.0.109 | `MIT OR Apache-2.0` |
| `moxcms` 0.8.1, `pxfm` 0.1.30 | `BSD-3-Clause OR Apache-2.0` |
| `zune-jpeg` 0.5.15, `zune-core` 0.5.4 | `MIT OR Apache-2.0 OR Zlib` |
| `rusty_dds` 0.11.6, `bcdec_rs` 0.2.1, `enum-primitive-derive` 0.2.2, `ruzstd` 0.9.1 | `MIT` |
| `byteorder` 1.5.0, `byteorder-lite` 0.1.0 | `Unlicense OR MIT` |
| `miniz_oxide` 0.8.9 | `MIT OR Zlib OR Apache-2.0` |

The JPEG decoder uses `zune-jpeg` directly. Its package and `zune-core` both include
`LICENSE-APACHE`, `LICENSE-MIT`, and `LICENSE-ZLIB`, which the CLI bundler collects.
KTX2 Zstandard supercompression uses `ruzstd` (no default features, `std` enabled, zero extra
transitive dependencies), whose package includes `LICENSE` (MIT).

The `bcdec_rs` archive also omits its
[MIT license](https://github.com/ScanMountGoat/image_dds/blob/5e1ef829f8c44980e21bdcda2e1ffb574b81b57b/LICENSE).
The bundler reproduces it and preserves the packaged `rusty_dds` `THIRD-PARTY-NOTICES.md`,
which credits `ddsfile`, `bcdec_rs`, and the original `bcdec`. The omitted texts are bundled
without fetching them during release. [Supported image profiles](crates/baozi-image-codec/README.md)

## Draco

The optional `baozi-draco` crate uses the Apache-2.0 `draco-core` codec from
[draco-rust](https://github.com/Filyus/draco-rust). Baozi's decoder regressions include
generated meshes compared with Google's [Draco 1.5.7](https://github.com/google/draco/tree/8786740086a9f4d83f44aa83badfbea4dce7a1b5).
The development-only reference implementation is not part of the Baozi package.

## Khronos glTF Sample Assets

`tools/consumers/assets/fixtures/upstream` contains unchanged selected models and notices from
[glTF-Sample-Assets](https://github.com/KhronosGroup/glTF-Sample-Assets), commit
`8f492390ddc7a2ae221a1369ef560589cf8c70fb`. Model content uses CC-BY-4.0 or CC0-1.0 as specified in
each original per-model `LICENSE.md`; metadocumentation and the Cesium logo have their separately
retained notices. The [fixture inventory](tools/consumers/assets/fixtures/README.md) identifies the
authors, exact models, scope, and checksums. Complete applicable license texts and upstream notices
are retained under that fixture directory. These assets are independent of Baozi's source license.
The `fuzz/corpus/draco_decode/khronos_box.bin` seed adds a decoder request prefix to the Draco
buffer from the Cesium Box model. The model authors and CC-BY-4.0 terms appear in the pinned
fixture metadata and license.
[Box fixture](tools/consumers/assets/fixtures/upstream/Models/Box/)
