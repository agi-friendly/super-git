import { copyFileSync, readdirSync, readFileSync, appendFileSync } from "node:fs";

for (const file of ["index.html", "app.css"]) copyFileSync("src/" + file, "dist/" + file);
for (const sheet of ["action_palette", "bookmarks", "manager", "primary_logs", "worktree_table", "branches", "tracking", "revision", "file_lines", "changes", "preview", "writer", "work_history", "columns", "draft", "draft_pins", "signals", "combined", "links", "ref_picker", "overview", "selected_panel", "follow_paths", "follow_changes", "fetch_review", "patch_reader"]) {
  appendFileSync("dist/app.css", readFileSync("src/" + sheet + ".css"));
}
if (readdirSync("dist").sort().join() !== "app.css,app.js,index.html") {
  throw Error("Unexpected dist entries. Use a fresh build directory.");
}
