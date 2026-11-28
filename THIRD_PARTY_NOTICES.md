# Third-Party Notices

Baozi-owned clean-room code is licensed as `MIT OR Apache-2.0`. The complete terms are in
`LICENSE-MIT` and `LICENSE-APACHE`.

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

The Crate decoder tests include `pixar-lbs-0.8.usdc`, a binary encoding of Pixar's
`testUsdSkelBakeSkinning/lbs.usda` at commit `363a7c8da8d1937072a5f0989e91faf72eb1fa76`.
It retains its upstream Tomorrow Open Source Technology License 1.0 and notice.
[License](crates/baozi-format-usd/src/usdc/fixtures/OpenUSD-LICENSE.txt) · [Notice](crates/baozi-format-usd/src/usdc/fixtures/OpenUSD-NOTICE.txt)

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
[encoding_rs](https://github.com/hsivonen/encoding_rs) for Lenient legacy text decoding.
The dependency is distributed under `(Apache-2.0 OR MIT) AND BSD-3-Clause`.
Its package includes `LICENSE-APACHE`, `LICENSE-MIT`, and `LICENSE-WHATWG`, which retains the
WHATWG (Apple, Google, Mozilla, Microsoft) notice for the applicable material.

## bevy_mikktspace

`baozi-postprocess` uses [bevy_mikktspace](https://github.com/bevyengine/bevy_mikktspace)
for MikkTSpace tangent generation. The Rust crate is distributed under
`Zlib AND (MIT OR Apache-2.0)`. Its packaged source retains the zlib notice for the
original MikkTSpace implementation by Morten S. Mikkelsen.

## Rayon

The optional `parallel` feature uses Rayon for post-processing work on a host-supplied pool.
Rayon and rayon-core ship under `MIT OR Apache-2.0` and include both license texts.
[Rayon](https://github.com/rayon-rs/rayon)

## Optional image codecs

`baozi-image-codec` uses the Rust `image` and `image-webp` crates for selected image formats,
`png` for PNG decoding and encoding, and `rusty_dds` for DDS decoding. `image`, `image-webp`
and `png` are licensed `MIT OR Apache-2.0`. `rusty_dds` is licensed `MIT`. Their published source
packages carry the applicable notices. The default facade does not enable `image-codec`.
[Supported image profiles](crates/baozi-image-codec/README.md)

## Khronos glTF Sample Assets

`tools/consumers/assets/fixtures/upstream` contains unchanged selected models and notices from
[glTF-Sample-Assets](https://github.com/KhronosGroup/glTF-Sample-Assets), commit
`8f492390ddc7a2ae221a1369ef560589cf8c70fb`. Model content uses CC-BY-4.0 or CC0-1.0 as specified in
each original per-model `LICENSE.md`; metadocumentation and the Cesium logo have their separately
retained notices. The [fixture inventory](tools/consumers/assets/fixtures/README.md) identifies the
authors, exact models, scope, and checksums. Complete applicable license texts and upstream notices
are retained under that fixture directory. These assets are independent of Baozi's source license.
