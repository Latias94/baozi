import { execFileSync } from "node:child_process";
import { parseArgs } from "node:util";
import { requestedFlavors } from "./flavors.mjs";

const root = new URL("../", import.meta.url);
const { values } = parseArgs({ options: { "no-build": { type: "boolean" } } });
if (!values["no-build"]) {
  for (const flavor of requestedFlavors()) {
    execFileSync(process.execPath, ["scripts/build.mjs", "--flavor", flavor], { cwd: root, stdio: "inherit" });
  }
}
execFileSync(process.execPath, ["--test", "test/session_memory.mjs"], { cwd: root, stdio: "inherit" });
