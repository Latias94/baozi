using Workerd = import "/workerd/workerd.capnp";

const config :Workerd.Config = (
  services = [(name = "baozi", worker = (
    compatibilityDate = "2024-11-01",
    modules = [
      (name = "entry.js", esModule = embed "workerd_worker.mjs"),
      (name = "workerd.js", esModule = embed "../dist/workerd.js"),
      (name = "web-init.js", esModule = embed "../dist/web-init.js"),
      (name = "index.js", esModule = embed "../dist/index.js"),
      (name = "wasm/required-exports.js", esModule = embed "../dist/wasm/required-exports.js"),
      (name = "wasm/web/baozi_wasm.js", esModule = embed "../dist/wasm/web/baozi_wasm.js"),
      (name = "baozi.wasm", wasm = embed "../dist/wasm/baozi_wasm_bg.wasm"),
      (name = "startup-only.wasm", wasm = 0x"0061736d0100000001040160000003020100071401105f5f7762696e6467656e5f737461727400000a040102000b"),
    ],
  ))],
);
