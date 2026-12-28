import { execFileSync } from "node:child_process";
import { appendFileSync, copyFileSync, readFileSync, readdirSync } from "node:fs";
import { fileURLToPath } from "node:url";

process.chdir(fileURLToPath(new URL(".", import.meta.url)));
const shared = "../../web";
execFileSync(process.execPath, [shared + "/node_modules/typescript/bin/tsc", "--project", "."],
  { stdio: "inherit" });
copyFileSync("index.html", "dist/index.html");
// Keep the Organizer palette and comparison layout without importing its
// profile, draft or write bridges into this three-command practice build.
copyFileSync(shared + "/src/app.css", "dist/app.css");
appendFileSync("dist/app.css", readFileSync(shared + "/src/changes.css"));
if (readdirSync("dist").sort().join() !== "app.css,app.js,index.html") {
  throw Error("Unexpected dist entries. Use a fresh build directory.");
}
