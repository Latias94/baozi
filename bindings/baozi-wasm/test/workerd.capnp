using Workerd = import "/workerd/workerd.capnp";

const config :Workerd.Config = (
  services = [(name = "baozi", worker = (
    compatibilityDate = "2024-11-01",
    modules = [
      (name = "entry.js", esModule = embed "workerd_worker.mjs"),
      (name = "workerd.js", esModule = embed "../dist/workerd.js"),
      (name = "index.js", esModule = embed "../dist/index.js"),
      (name = "wasm/web/baozi_wasm.js", esModule = embed "../dist/wasm/web/baozi_wasm.js"),
      (name = "baozi.wasm", wasm = embed "../dist/wasm/baozi_wasm_bg.wasm"),
      (name = "empty.wasm", wasm = 0x"0061736d01000000"),
    ],
  ))],
);
