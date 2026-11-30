# Load glTF into a browser viewer

Fetch the primary glTF or GLB, discover its external buffers and images, and fetch those
dependencies into `MemoryAssetIo`. Baozi imports the populated namespace synchronously. This
example exports an embedded GLB in memory for a viewer or a download. A CPU-heavy import can
run in a dedicated Web Worker using the same staging flow. [Runnable memory example](../../crates/baozi/examples/wasm_memory_io.rs)

## Set up the browser crate

Create a library with the following manifest and build it with `wasm-pack build --target web`.
Use a path dependency for the unreleased `0.1.0` API. Adjust the path to your Baozi checkout.

```toml
[package]
name = "viewer-assets"
version = "0.1.0"
edition = "2024"

[lib]
crate-type = ["cdylib"]

[dependencies]
baozi = { path = "../baozi/crates/baozi", default-features = false, features = ["format-gltf", "export"] }
js-sys = "0.3"
wasm-bindgen = "0.2"
wasm-bindgen-futures = "0.4"
```

Add `fetch-asset.js` next to `Cargo.toml`. Fetch one resource at a time and bound the body as
it arrives. `mode: "same-origin"` enforces the browser's origin check and `redirect: "error"`
keeps the fetched asset at its declared URL. The resource cap applies to the bytes the browser
returns after any HTTP content decoding.

```javascript
export async function fetchAsset(url, limit) {
  const response = await fetch(url, {
    mode: "same-origin",
    credentials: "same-origin",
    redirect: "error",
  });
  if (!response.ok || !response.body) {
    throw new Error(`Could not fetch ${url} (${response.status})`);
  }
  const reader = response.body.getReader();
  const chunks = [];
  let size = 0;
  try {
    for (;;) {
      const { done, value } = await reader.read();
      if (done) break;
      if (value.byteLength > limit - size) {
        await reader.cancel();
        throw new Error(`Asset exceeds its byte allowance: ${url}`);
      }
      size += value.byteLength;
      chunks.push(value);
    }
  } finally {
    reader.releaseLock();
  }
  const bytes = new Uint8Array(size);
  let offset = 0;
  for (const chunk of chunks) {
    bytes.set(chunk, offset);
    offset += chunk.byteLength;
  }
  return bytes;
}
```

## Prefetch and import

In `src/lib.rs`, use the same resolver for discovery and for the eventual import. The importer
normalizes each authored reference before it calls `resolve`. Fetch the resolved `AssetPath`
returned by discovery, including any surviving escaped characters and query parameters.
Dependency discovery leaves data URIs in the primary asset and can report dependencies from
unselected glTF scenes. This recipe stages the whole returned catalog.

```rust
use baozi::io::AssetHandle;
use baozi::{
    AssetIo, AssetPath, ExportMode, Exporter, ImportLimits, ImportMode, Importer, IoError,
    MemoryAssetIo,
};
use js_sys::Uint8Array;
use wasm_bindgen::prelude::*;

#[wasm_bindgen(module = "/fetch-asset.js")]
extern "C" {
    #[wasm_bindgen(catch, js_name = fetchAsset)]
    async fn fetch_asset(url: &str, limit: u32) -> Result<Uint8Array, JsValue>;
}

#[derive(Default)]
struct BrowserAssets(MemoryAssetIo);

impl AssetIo for BrowserAssets {
    fn open(&self, path: &AssetPath) -> Result<AssetHandle, IoError> {
        self.0.open(path)
    }

    fn resolve(&self, origin: &AssetPath, reference: &str) -> Result<AssetPath, IoError> {
        Ok(origin.resolve_uri_same_origin(reference)?)
    }
}

fn js_error(error: impl std::fmt::Display) -> JsValue {
    JsValue::from_str(&error.to_string())
}

async fn stage(
    io: &mut BrowserAssets,
    path: AssetPath,
    limits: &ImportLimits,
    remaining: &mut u64,
) -> Result<(), JsValue> {
    if io.0.get(&path).is_some() {
        return Ok(());
    }
    if io.0.len() >= limits.max_files {
        return Err(js_error("asset file limit exceeded"));
    }
    let cap = u32::try_from((*remaining).min(limits.max_file_bytes)).unwrap_or(u32::MAX);
    let bytes = fetch_asset(path.as_str(), cap).await?;
    let length = u64::from(bytes.length());
    if length > u64::from(cap) {
        return Err(js_error("asset byte limit exceeded"));
    }
    *remaining -= length;
    io.0.insert(path, bytes.to_vec());
    Ok(())
}

#[wasm_bindgen]
pub async fn load_glb(page_url: &str, asset_url: &str) -> Result<Vec<u8>, JsValue> {
    let page = AssetPath::new(page_url).map_err(js_error)?;
    let primary = page.resolve_uri_same_origin(asset_url).map_err(js_error)?;
    let limits = ImportLimits {
        max_files: 128,
        max_file_bytes: 64 * 1024 * 1024,
        max_total_bytes: 256 * 1024 * 1024,
        ..ImportLimits::default()
    };
    let importer = Importer::default().with_mode(ImportMode::Strict).with_limits(limits);
    let mut remaining = limits.max_total_bytes;
    let mut io = BrowserAssets::default();
    stage(&mut io, primary.clone(), &limits, &mut remaining).await?;
    for dependency in importer.list_dependencies_asset(&io, &primary).map_err(js_error)? {
        let path = dependency.resolved.ok_or_else(|| {
            js_error(format!("dependency is outside the asset origin: {}", dependency.reference))
        })?;
        stage(&mut io, path, &limits, &mut remaining).await?;
    }

    let scene = importer.read_asset(&io, &primary).map_err(js_error)?.scene;
    let (assets, _) = Exporter::default()
        .with_mode(ExportMode::Strict)
        .export_to_memory("prepared.glb", &scene)
        .map_err(js_error)?;
    Ok(assets.primary)
}
```

Use a module script on the same HTTP(S) origin as the asset. `load_glb` returns a `Uint8Array`.
Pass those bytes to a GLB loader or provide a temporary object URL when the renderer expects one.
If the endpoint always serves glTF or GLB under opaque names, add `.with_format_id("gltf")`
to the importer to use the same explicit format for discovery and import.

```javascript
import init, { load_glb } from "./pkg/viewer_assets.js";

await init();
const glb = await load_glb(window.location.href, "./models/robot.gltf");
const url = URL.createObjectURL(new Blob([glb], { type: "model/gltf-binary" }));
try {
  const link = document.createElement("a");
  link.href = url;
  link.download = "robot.glb";
  link.textContent = "Download prepared GLB";
  document.body.append(link);
  window.addEventListener("pagehide", () => URL.revokeObjectURL(url), { once: true });
} catch (error) {
  URL.revokeObjectURL(url);
  throw error;
}
```

The example applies one budget to staging and a fresh `ImportLimits` budget to the subsequent
import. The import also accounts for recognized decoder allocations. Choose limits for the
browser's memory budget, including the transient JS and WASM copies. Revoke any temporary
viewer URLs after their loaders finish. `ExportMode::Strict` returns a format loss error if an
authored feature cannot be written to the GLB.
[Asset IO boundary](../security/parser-threat-model.md) · [Format support](../formats/support-matrix.md)

## Optional browser features

Keep `default-features = false` and add only the capabilities your viewer needs.

| Baozi feature | Browser use |
| --- | --- |
| `draco` | Includes `format-gltf` and the Rust Draco 2.2 mesh decoder. It can read supported `KHR_draco_mesh_compression` assets. It does not encode Draco or support Draco point clouds. |
| `binary-derive` | Enables `#[derive(BinaryRead)]` via `baozi::import::util::BinaryRead` for a custom format. The macro runs on the build host and the generated bounded reader runs in WASM. |
| `image-codec` | Adds `DecodeImagesToRaw` for RGBA8 upload and `TextureTranscoder` for PNG, WebP, or KTX2 UASTC output. The codecs use in-memory payloads and do not fetch external images. |
| `format-usd,export` | Imports the supported OpenUSD profile and writes USDA, USDC, or USDZ in memory. Use `export_to_bytes("model.usdz", &scene)` for a self-contained package or `export_to_memory("model.usdc", &scene)` for a standalone layer and its texture sidecars. Display still requires a viewer that understands the output. |
| `archive` | Exposes a bounded `ZipAssetIo` backend for stored or DEFLATE-compressed assets already in memory. |

With a separate texture loader, set `ImageLoadPolicy::ExternalRefOnly` to keep referenced
images unopened by Baozi while still loading inline image payloads. Adjust the prefetch step
too if you want to avoid downloading separate image files. Keep fetching buffers and any
other dependencies required for the scene.

Baozi's WASM paths do not require a native filesystem or a Rayon pool. The `parallel`
feature uses a serial fallback on `wasm32-unknown-unknown`. Use separate Web Workers when
you want concurrent viewer jobs. Check the combined CI compile profile from the Baozi checkout.

```sh
rustup target add --toolchain 1.88.0 wasm32-unknown-unknown
cargo +1.88.0 check --locked -p baozi --no-default-features \
  --features all-formats,postprocess,archive,export,eval-derive,binary-derive,image-codec,draco,parallel \
  --target wasm32-unknown-unknown
```

This checks the Rust feature graph and target build. It does not exercise browser fetch,
renderer upload, or GPU support for the chosen texture encoding.
[CI and portability](../contributing/ci.md)
