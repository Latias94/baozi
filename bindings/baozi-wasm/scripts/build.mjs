import { execFileSync } from "node:child_process";
import { cpSync, existsSync, mkdirSync, mkdtempSync, readFileSync, renameSync, rmSync, writeFileSync } from "node:fs";
import { join, relative } from "node:path";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("../", import.meta.url));
const dist = join(root, "dist");
const workRoot = join(root, "pkg");
const targets = ["bundler", "web", "nodejs"];
const licenses = ["LICENSE-APACHE", "LICENSE-MIT"];
const wasmName = "baozi_wasm";

function runtimeFiles(target) {
  const files = [`${wasmName}.js`, `${wasmName}_bg.wasm`];
  if (target === "bundler") files.push(`${wasmName}_bg.js`);
  return files;
}

function checkPackage(directory) {
  const required = [
    ...["index", "bundler", "web", "node"].flatMap((name) => [`${name}.js`, `${name}.d.ts`]),
    ...licenses,
    ...targets.flatMap((target) => runtimeFiles(target).map((file) => join("wasm", target, file))),
    join("wasm", "nodejs", "package.json"),
  ];
  for (const file of required) {
    if (!existsSync(join(directory, file))) {
      throw new Error(`Missing package file ${file}. Run npm run build before packing.`);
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

  const directory = join(output, "wasm", target);
  mkdirSync(directory, { recursive: true });
  for (const file of runtimeFiles(target)) {
    cpSync(join(generated, file), join(directory, file));
  }
  const snippets = join(generated, "snippets");
  if (existsSync(snippets)) cpSync(snippets, join(directory, "snippets"), { recursive: true });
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
    for (const license of licenses) cpSync(join(root, "..", "..", license), join(output, license));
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
