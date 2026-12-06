import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { isAbsolute, relative } from "node:path";
import { fileURLToPath } from "node:url";
import { rollup } from "rollup";

// Bridge the bundler target's WASM ESM imports while keeping JS glue in the same bundle.
const wasmImports = {
  name: "wasm-esm",
  load(path) {
    if (!path.endsWith(".wasm")) return null;
    const module = new WebAssembly.Module(readFileSync(path));
    const namespaces = [...new Set(WebAssembly.Module.imports(module).map(({ module }) => module))];
    const imports = namespaces.map((name, index) => `import * as imports${index} from ${JSON.stringify(name)};`);
    const bindings = namespaces.map((name, index) => `${JSON.stringify(name)}: imports${index}`);
    const exports = WebAssembly.Module.exports(module).map(({ name }, index) => {
      const binding = name === "__wbindgen_start" ? "wasmStart" : `value${index}`;
      return `const ${binding} = instance.exports[${JSON.stringify(name)}]; export { ${binding} as ${JSON.stringify(name)} };`;
    });
    return `import { readFileSync } from "node:fs";
      ${imports.join("\n")}
      const module = new WebAssembly.Module(readFileSync(${JSON.stringify(path)}));
      const instance = new WebAssembly.Instance(module, { ${bindings.join(", ")} });
      ${exports.join("\n")}`;
  },
};

export async function assertBundledApi(root, bzi) {
  const flavorDir = fileURLToPath(root);
  const { sideEffects } = JSON.parse(readFileSync(new URL("package.json", root), "utf8"));
  const entry = "\0flavor-consumer";
  const bundle = await rollup({
    input: entry,
    external: ["node:fs"],
    treeshake: {
      moduleSideEffects(id) {
        // Apply the generated package's exact relative sideEffects paths to Rollup modules.
        return !isAbsolute(id) || sideEffects.includes(`./${relative(flavorDir, id).replaceAll("\\", "/")}`);
      },
    },
    plugins: [{
      name: "flavor-consumer",
      resolveId(id) { return id === entry ? id : null; },
      load(id) {
        if (id === entry) {
          const flavorEntry = fileURLToPath(new URL("bundler.js", root));
          return `import { checkRecipeBzi } from ${JSON.stringify(flavorEntry)};
            export function check(source) { return checkRecipeBzi(source); }`;
        }
        return null;
      },
    }, wasmImports],
  });
  try {
    const { output: [{ code }] } = await bundle.generate({ format: "es" });
    assert(/__wbg_set_wasm\(\w+\);/.test(code), "Bundler stripped the WASM exports setter.");
    assert(/\bwasmStart\(\);/.test(code), "Bundler stripped the __wbindgen_start call.");
    const { check } = await import(`data:text/javascript;base64,${Buffer.from(code).toString("base64")}`);
    const report = JSON.parse(check(bzi));
    assert.equal(report.passed, true, JSON.stringify(report.diagnostics));
  } finally {
    await bundle.close();
  }
}
