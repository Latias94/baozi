import { execFileSync } from "node:child_process";
import { existsSync } from "node:fs";

const root = new URL("../", import.meta.url);
const preview = new URL("pkg/flavors/preview/index.js", root);
if (!existsSync(preview)) {
  execFileSync(process.execPath, ["scripts/build.mjs", "--flavor", "preview"], { cwd: root, stdio: "inherit" });
}
execFileSync(process.execPath, ["--test", "test/session_memory.mjs"], { cwd: root, stdio: "inherit" });
