import { copyFileSync, readdirSync } from "node:fs";

for (const file of ["index.html", "app.css"]) copyFileSync("src/" + file, "dist/" + file);
if (readdirSync("dist").sort().join() !== "app.css,app.js,index.html") {
  throw Error("Unexpected dist entries. Use a fresh build directory.");
}
