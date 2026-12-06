import { execFileSync } from "node:child_process";
import { cpSync, existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, renameSync, rmSync, writeFileSync } from "node:fs";
import { dirname, join, relative } from "node:path";
import { fileURLToPath } from "node:url";
import { parseArgs } from "node:util";

const root = fileURLToPath(new URL("../", import.meta.url));
const dist = join(root, "dist");
const workRoot = join(root, "pkg");
const targets = ["bundler", "web", "nodejs"];
const flavors = new Map([
  ["default", ""],
  ["session", "session"],
  ["preview", "preview"],
  ["preview-csg", "preview,model-csg"],
]);
const licenses = ["LICENSE-APACHE", "LICENSE-MIT"];
const wasmName = "baozi_wasm";
const binary = `${wasmName}_bg.wasm`;
const bundlerImports = `${wasmName}_bg.js`;
const binaryPaths = {
  bundler: [`"./${binary}"`, `"../${binary}"`],
  web: [`'${binary}'`, `'../${binary}'`],
  nodejs: [`\${__dirname}/${binary}`, `\${__dirname}/../${binary}`],
};

function replaceReference(glue, from, to, target) {
  if (!glue.includes(from)) throw new Error(`Missing ${from} reference in ${target} WASM glue.`);
  return glue.replaceAll(from, to);
}

function checkPackage(directory, flavor) {
  const entries = ["index", "bundler", "web", "node", "workerd"];
  if (flavor !== "default") entries.push("session", "session-workerd");
  const required = [
    ...entries.flatMap((name) => [`${name}.js`, `${name}.d.ts`]),
    "web-init.js",
    "wasm-module.d.ts",
    join("wasm", binary),
    join("wasm", "required-exports.js"),
    join("wasm", bundlerImports),
    ...targets.map((target) => join("wasm", target, `${wasmName}.js`)),
    join("wasm", "nodejs", "package.json"),
  ];
  for (const file of required) {
    if (!existsSync(join(directory, file))) {
      throw new Error(`Missing package file ${file}. Run npm run build before packing.`);
    }
  }
  for (const license of licenses) {
    const file = join(root, license);
    if (!existsSync(file) || !readFileSync(file).equals(readFileSync(join(root, "..", "..", license)))) {
      throw new Error(`Missing or mismatched package license ${license}.`);
    }
  }
  const notices = join(root, "THIRD_PARTY_NOTICES.md");
  if (!existsSync(notices) || !readFileSync(notices, "utf8").trim()) {
    throw new Error("Missing or empty THIRD_PARTY_NOTICES.md.");
  }
  const files = readdirSync(directory, { recursive: true });
  const wasmFiles = files.filter((file) => file.endsWith(".wasm"));
  if (wasmFiles.length !== 1) throw new Error("Expected exactly one shared WASM binary.");
  if (flavor === "default" && files.some((file) => /^(?:session|model)[-\w]*(?:\.d)?\.[jt]s$/.test(file))) {
    throw new Error("The default package must exclude opt-in bindings.");
  }
  for (const target of targets) {
    const glue = readFileSync(join(directory, "wasm", target, `${wasmName}.js`), "utf8");
    if (!glue.includes(binaryPaths[target][1])) {
      throw new Error(`The ${target} glue must reference the shared WASM binary.`);
    }
    if (flavor === "default" && /\b(?:WasmSession|checkRecipeBzi|formatSourceBzi)\b/.test(glue)) {
      throw new Error(`The default ${target} glue must exclude opt-in APIs.`);
    }
  }
  const nodePackage = JSON.parse(readFileSync(join(directory, "wasm", "nodejs", "package.json"), "utf8"));
  if (nodePackage.type !== "commonjs") throw new Error("The Node WASM glue requires a CommonJS package scope.");
}

function makeWebInitRetryable(glue) {
  const finalize = /^function __wbg_finalize_init\([^\n]*\) \{\n([\s\S]*?)^\}/m;
  const startup = "    wasm.__wbindgen_start();";
  const body = glue.match(finalize)?.[1];
  if (!body?.includes(startup)) throw new Error("Missing startup in the web WASM finalizer.");
  // Keep the reset list in sync with whichever views this wasm-bindgen version generates.
  const resetViews = body.match(/^    cached\w+Memory\w* = null;$/gm) ?? [];
  const guarded = [
    "    try {",
    `    ${startup}`,
    "    } catch (error) {",
    "        wasm = undefined;",
    "        wasmInstance = undefined;",
    "        wasmModule = undefined;",
    ...resetViews.map((line) => `    ${line}`),
    "        throw error;",
    "    }",
  ].join("\n");
  return glue.replace(finalize, (finalizer) => finalizer.replace(startup, guarded));
}

function buildTarget(target, work, output, offline, features) {
  const generated = join(work, target);
  const args = [
    "build", ".", "--release", "--target", target,
    "--out-dir", relative(root, generated), "--out-name", wasmName,
    "--no-pack", "--no-typescript",
    ...(offline ? ["--mode", "no-install"] : []),
    "--", "--locked",
    ...(features ? ["--features", features] : []),
  ];
  const env = offline ? { ...process.env, CARGO_NET_OFFLINE: "true" } : process.env;
  execFileSync("wasm-pack", args, { cwd: root, env, stdio: "inherit" });

  const wasmDirectory = join(output, "wasm");
  const directory = join(wasmDirectory, target);
  mkdirSync(directory, { recursive: true });
  const candidate = readFileSync(join(generated, binary));
  const shared = join(wasmDirectory, binary);
  if (!existsSync(shared)) {
    writeFileSync(shared, candidate);
  } else if (!readFileSync(shared).equals(candidate)) {
    throw new Error(`The ${target} WASM binary differs from the shared binary.`);
  }

  const entry = `${wasmName}.js`;
  const [from, to] = binaryPaths[target];
  let glue = replaceReference(readFileSync(join(generated, entry), "utf8"), from, to, target);
  if (target === "bundler") {
    // The binary resolves its JavaScript imports from the shared directory.
    cpSync(join(generated, bundlerImports), join(wasmDirectory, bundlerImports));
    glue = replaceReference(glue, `"./${bundlerImports}"`, `"../${bundlerImports}"`, target);
  }
  if (target === "web") glue = makeWebInitRetryable(glue);
  writeFileSync(join(directory, entry), glue);

  const snippets = join(generated, "snippets");
  if (existsSync(snippets)) {
    const snippetParent = target === "bundler" ? wasmDirectory : directory;
    cpSync(snippets, join(snippetParent, "snippets"), { recursive: true });
  }
  if (target === "nodejs") {
    writeFileSync(join(directory, "package.json"), '{"type":"commonjs"}\n');
  }
}

function build(destination, flavor, offline) {
  mkdirSync(workRoot, { recursive: true });
  const work = mkdtempSync(join(workRoot, "build-"));
  const output = join(work, "dist");
  const previous = join(work, "previous-dist");
  try {
    const tsc = join(root, "node_modules", "typescript", "bin", "tsc");
    const optIn = flavor !== "default";
    const config = optIn ? "tsconfig.session.json" : "tsconfig.json";
    execFileSync(process.execPath, [tsc, "-p", config, "--outDir", output], { cwd: root, stdio: "inherit" });
    for (const target of targets) buildTarget(target, work, output, offline, flavors.get(flavor));
    const module = new WebAssembly.Module(readFileSync(join(output, "wasm", binary)));
    const requiredExports = WebAssembly.Module.exports(module);
    writeFileSync(join(output, "wasm", "required-exports.js"), `export const requiredExports = ${JSON.stringify(requiredExports)};\n`);
    writeFileSync(join(output, "wasm-module.d.ts"), `import type { WasmModule } from "./index.js";\ndeclare const module: WasmModule;\nexport default module;\n`);
    if (optIn) {
      // Keep the shared scene implementation available while adding opt-in APIs to each entry.
      for (const file of readdirSync(output).filter((name) => /\.(?:js|d\.ts)$/.test(name))) {
        const path = join(output, file);
        const content = readFileSync(path, "utf8");
        if (content.includes('"./index.js"')) {
          writeFileSync(path, content.replaceAll('"./index.js"', '"./scene-api.js"'));
        }
      }
      for (const ext of ["js", "d.ts"]) {
        renameSync(join(output, `index.${ext}`), join(output, `scene-api.${ext}`));
        writeFileSync(join(output, `index.${ext}`), `export * from "./node.js";\nexport { default } from "./node.js";\n`);
      }
      for (const entry of ["node", "web", "workerd", "bundler"]) {
        const session = entry === "workerd" ? "session-workerd" : `session-${entry}`;
        for (const ext of ["js", "d.ts"]) {
          const path = join(output, `${entry}.${ext}`);
          writeFileSync(path, `${readFileSync(path, "utf8")}\nexport * from "./${session}.js";\n`);
        }
      }
      writeFileSync(join(output, "package.json"), `${JSON.stringify({
        type: "module",
        sideEffects: [
          "./bundler.js",
          "./node.js",
          `./wasm/bundler/${wasmName}.js`,
          `./wasm/nodejs/${wasmName}.js`,
          `./wasm/${bundlerImports}`,
          `./wasm/${binary}`,
        ],
      }, null, 2)}\n`);
    }
    checkPackage(output, flavor);

    mkdirSync(dirname(destination), { recursive: true });
    if (existsSync(destination)) renameSync(destination, previous);
    try {
      renameSync(output, destination);
    } catch (error) {
      if (existsSync(previous) && !existsSync(destination)) renameSync(previous, destination);
      throw error;
    }
  } finally {
    rmSync(work, { recursive: true, force: true });
  }
}

const { values } = parseArgs({ options: {
  flavor: { type: "string", default: "default" },
  offline: { type: "boolean" },
  check: { type: "boolean" },
} });
const { flavor, offline, check } = values;
if (!flavors.has(flavor)) throw new Error(`Unknown WASM flavor ${flavor}.`);
const destination = flavor === "default" ? dist : join(workRoot, "flavors", flavor);
if (check) {
  checkPackage(destination, flavor);
} else {
  build(destination, flavor, offline || process.env.CARGO_NET_OFFLINE === "true");
}
