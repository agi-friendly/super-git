import { copyFileSync, readdirSync, readFileSync, appendFileSync } from "node:fs";

for (const file of ["index.html", "app.css"]) copyFileSync("src/" + file, "dist/" + file);
for (const sheet of ["manager", "tracking", "revision", "changes", "preview", "columns", "draft", "signals", "combined", "links", "ref_picker", "overview", "selected_panel"]) {
  appendFileSync("dist/app.css", readFileSync("src/" + sheet + ".css"));
}
if (readdirSync("dist").sort().join() !== "app.css,app.js,index.html") {
  throw Error("Unexpected dist entries. Use a fresh build directory.");
}
