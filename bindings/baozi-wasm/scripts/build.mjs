import { execFileSync } from "node:child_process";
import { cpSync, existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, renameSync, rmSync, writeFileSync } from "node:fs";
import { join, relative } from "node:path";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("../", import.meta.url));
const dist = join(root, "dist");
const workRoot = join(root, "pkg");
const targets = ["bundler", "web", "nodejs"];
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

function checkPackage(directory) {
  const required = [
    ...["index", "bundler", "web", "node"].flatMap((name) => [`${name}.js`, `${name}.d.ts`]),
    join("wasm", binary),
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
  const wasmFiles = readdirSync(directory, { recursive: true }).filter((file) => file.endsWith(".wasm"));
  if (wasmFiles.length !== 1) throw new Error("Expected exactly one shared WASM binary.");
  for (const target of targets) {
    const glue = readFileSync(join(directory, "wasm", target, `${wasmName}.js`), "utf8");
    if (!glue.includes(binaryPaths[target][1])) {
      throw new Error(`The ${target} glue must reference the shared WASM binary.`);
    }
  }
  const nodePackage = JSON.parse(readFileSync(join(directory, "wasm", "nodejs", "package.json"), "utf8"));
  if (nodePackage.type !== "commonjs") throw new Error("The Node WASM glue requires a CommonJS package scope.");
}

function buildTarget(target, work, output, offline) {
  const generated = join(work, target);
  const args = [
    "build", ".", "--release", "--target", target,
    "--out-dir", relative(root, generated), "--out-name", wasmName,
    "--no-pack", "--no-typescript",
    ...(offline ? ["--mode", "no-install"] : []),
    "--", "--locked",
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

function build(offline) {
  mkdirSync(workRoot, { recursive: true });
  const work = mkdtempSync(join(workRoot, "build-"));
  const output = join(work, "dist");
  const previous = join(work, "previous-dist");
  try {
    const tsc = join(root, "node_modules", "typescript", "bin", "tsc");
    execFileSync(process.execPath, [tsc, "--outDir", output], { cwd: root, stdio: "inherit" });
    for (const target of targets) buildTarget(target, work, output, offline);
    checkPackage(output);

    if (existsSync(dist)) renameSync(dist, previous);
    try {
      renameSync(output, dist);
    } catch (error) {
      if (existsSync(previous) && !existsSync(dist)) renameSync(previous, dist);
      throw error;
    }
  } finally {
    rmSync(work, { recursive: true, force: true });
  }
}

const [flag, ...extra] = process.argv.slice(2);
if (extra.length || ![undefined, "--offline", "--check"].includes(flag)) {
  throw new Error("Usage: node scripts/build.mjs [--offline|--check]");
}
if (flag === "--check") {
  checkPackage(dist);
} else {
  build(flag === "--offline" || process.env.CARGO_NET_OFFLINE === "true");
}
