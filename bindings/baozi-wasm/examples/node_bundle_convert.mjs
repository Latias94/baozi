#!/usr/bin/env node
import { readFile, readdir, writeFile } from "node:fs/promises";
import { join } from "node:path";

import { BaoziError, hasErrors, hasWarnings, loadBundle } from "@baozi3d/wasm/node";

const OBJ = `mtllib triangle.mtl
o Triangle
v 0 0 0
v 1 0 0
v 0 1 0
vt 0 0
vt 1 0
vt 0 1
vn 0 0 1
usemtl Orange
f 1/1/1 2/2/1 3/3/1
`;
const MTL = `newmtl Orange
Kd 1 1 1
map_Kd textures/albedo.png
`;
// A 1×1 orange RGB PNG.
const PNG = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAIAAACQd1PeAAAADElEQVR4nGP436AAAAQhAaBNvzKQAAAAAElFTkSuQmCC";

function demoBundle() {
  const encoder = new TextEncoder();
  return new Map([
    ["triangle.obj", encoder.encode(OBJ)],
    ["triangle.mtl", encoder.encode(MTL)],
    ["textures/albedo.png", new Uint8Array(Buffer.from(PNG, "base64"))],
  ]);
}

/** @returns {Promise<Map<string, Uint8Array>>} */
async function readBundle(directory) {
  const files = new Map();
  async function visit(folder, prefix) {
    for (const entry of await readdir(folder, { withFileTypes: true })) {
      const path = join(folder, entry.name);
      const key = prefix + entry.name;
      if (entry.isDirectory()) await visit(path, `${key}/`);
      else if (entry.isFile()) files.set(key, await readFile(path));
    }
  }
  await visit(directory, "");
  return files;
}

/** @param {import("@baozi3d/wasm/node").ProgressEvent} event */
function showProgress({ stage, fraction, path }) {
  const progress = fraction === null ? "" : ` ${Math.round(fraction * 100)}%`;
  console.error(`${stage}${progress}${path ? ` ${path}` : ""}`);
}

async function main(args) {
  if (args.length === 1 || args.length > 3) {
    console.error("Usage: node examples/node_bundle_convert.mjs [PRIMARY BUNDLE_DIR [OUT_GLB]]");
    process.exitCode = 1;
    return;
  }
  const [primary = "triangle.obj", directory, output] = args;
  const files = directory === undefined ? demoBundle() : await readBundle(directory);
  /** @type {import("@baozi3d/wasm/node").ImportLimits} */
  const limits = { maxFiles: 128, maxFileBytes: 32 * 1024 ** 2, maxTotalBytes: 128 * 1024 ** 2 };
  const { scene, format, diagnostics, observedAssets } = loadBundle(primary, files, {
    limits,
    onProgress: showProgress,
  });
  try {
    const summary = scene.summary();
    const quality = scene.quality();
    const features = scene.inspectFeatures();
    scene.validate();
    const result = scene.exportBytes("output.glb", { compression: "meshopt", onProgress: showProgress });
    if (output !== undefined) await writeFile(output, result.bytes);

    console.log(JSON.stringify({
      format, summary, quality, features, observedAssets,
      hasWarnings: hasWarnings(diagnostics),
      hasErrors: hasErrors(diagnostics),
      export: {
        byteLength: result.bytes.length,
        output,
        hasWarnings: hasWarnings(result.diagnostics),
        hasErrors: hasErrors(result.diagnostics),
        lossOccurred: result.lossOccurred,
        diagnosticsTruncated: result.diagnosticsTruncated,
      },
    }, null, 2));
  } finally {
    scene.free();
  }
}

try {
  await main(process.argv.slice(2));
} catch (error) {
  if (error instanceof BaoziError) {
    const { kind, code, message, diagnostics } = error;
    console.error(JSON.stringify({ kind, code, message, diagnostics }, null, 2));
  } else {
    console.error(error);
  }
  process.exitCode = 1;
}
