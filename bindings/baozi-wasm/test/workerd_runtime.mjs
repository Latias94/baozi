import { execFileSync, spawnSync } from "node:child_process";
import { createRequire } from "node:module";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const require = createRequire(import.meta.url);

function fromPackage(wranglerPackage) {
  try {
    const resolve = wranglerPackage ? createRequire(wranglerPackage).resolve : require.resolve;
    return join(dirname(resolve("workerd/package.json")), "bin", process.platform === "win32" ? "workerd.exe" : "workerd");
  } catch (error) {
    if (error.code !== "MODULE_NOT_FOUND") throw error;
    return undefined;
  }
}

function findWorkerd() {
  if (process.env.WORKERD_BIN) return process.env.WORKERD_BIN;
  if (spawnSync("workerd", ["--version"], { stdio: "ignore" }).status === 0) return "workerd";
  const installed = fromPackage();
  if (installed) return installed;
  const npm = process.env.npm_execpath;
  if (npm) {
    const globalRoot = execFileSync(process.execPath, [npm, "root", "-g"], { encoding: "utf8" }).trim();
    for (const location of [require.resolve.paths("wrangler") ?? [], [globalRoot]].flat()) {
      const workerd = fromPackage(join(location, "wrangler", "package.json"));
      if (workerd) return workerd;
    }
  }
  throw new Error("workerd was not found. Install workerd or Wrangler, or set WORKERD_BIN.");
}

const workerd = findWorkerd();
execFileSync(workerd, ["--version"], { stdio: "inherit" });
const config = execFileSync(workerd, ["compile", "--config-only", fileURLToPath(new URL("workerd.capnp", import.meta.url))], {
  maxBuffer: 32 * 1024 * 1024,
});
execFileSync(workerd, ["test", "--binary", "-"], { input: config, stdio: ["pipe", "inherit", "inherit"] });
