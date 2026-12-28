import { execFileSync } from "node:child_process";
import { copyFileSync, readdirSync } from "node:fs";
import { fileURLToPath } from "node:url";

const here = new URL(".", import.meta.url);
// Reuse the pinned compiler without relying on a global tsc or a command shell.
const compiler = process.platform === "win32" ? "typescript/bin/tsc" : ".bin/tsc";
const tsc = fileURLToPath(new URL("../../web/node_modules/" + compiler, here));
execFileSync(process.execPath, [tsc, "-p", "tsconfig.json"], { cwd: here, stdio: "inherit" });
for (const file of ["index.html", "app.css"]) {
  copyFileSync(new URL(file, here), new URL("dist/" + file, here));
}
if (readdirSync(new URL("dist/", here)).sort().join() !== "app.css,app.js,index.html") {
  throw Error("Unexpected files in the practice build directory.");
}
