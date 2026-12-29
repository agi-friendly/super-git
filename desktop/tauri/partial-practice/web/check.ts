// Drive the packaged controls. Only the native check role can script
// a decision, and no commit or record data leaves the page in the report.
async function checkDisplay(settled: () => Promise<void>) {
  const expect = (ok: boolean) => { if (!ok) throw Error(); };
  const rows = (el("rows") as HTMLTableSectionElement).rows;
  const warnings = el("warnings").children;
  const state = () => el("status").dataset.state;
  const click = async (id: string) => {
    expect(!button(id).disabled && !button(id).closest("[hidden]"));
    button(id).click();
    await settled();
  };
  const empty = () => {
    expect(el("results").hidden && !el("intro").hidden && !el("head").textContent);
    expect(!rows.length && !warnings.length && button("clear").disabled && button("next").disabled);
    expect(!el("branch").textContent && !button("choose-folder").disabled);
    expect(!document.querySelector("#main, #linked, input, select"));
  };
  empty();
  await click("choose-folder");
  expect(state() === "cancelled");
  empty();

  let mainHead = "";
  for (const choice of ["main", "linked"] as const) {
    const main = choice === "main";
    const total = main ? 208 : 212;
    const names = ["empty", "missing", "moved", "offline", "outside"];
    if (main) names.splice(1, 0, "linked");
    const seen = new Set<string>();
    await click("choose-folder");
    const head = el("head").textContent || "";
    expect(!!head && head !== mainHead);
    if (main) mainHead = head;
    for (const offset of [0, 100, 200]) {
      if (offset) await click("next");
      expect(state() === "ready" && !el("results").hidden && el("intro").hidden);
      expect(!button("choose-folder").disabled && el("head").textContent === head);
      expect(el("branch").textContent === (main ? "Main · HEAD · main" : "Linked · HEAD · topic"));
      expect(names.length === warnings.length && names.every((name, i) =>
        warnings[i].firstChild?.textContent === name &&
        warnings[i].lastChild?.textContent === (name === "offline" ? "Unverified · Locked" : "Unverified")));
      expect(!el("warnings").querySelector("button, a, input, [tabindex]"));
      expect(rows.length === Math.min(total - offset, 100) && button("next").disabled === (offset === 200));
      expect(el("count").textContent === (offset + 1) + "–" + (offset + rows.length) + " of " + total);
      if (!offset) expect(rows[0].cells[1].title === head);
      if (offset === 100) expect(rows[0].querySelector(".merge")?.textContent === "Merge");
      for (const [index, row] of [...rows].entries()) {
        const sha = row.cells[1].title;
        expect(!seen.has(sha) && row.cells[0].textContent === String(offset + index + 1));
        expect(row.cells[1].textContent === sha.slice(0, 12) && row.querySelector(".subject")?.childElementCount === 0);
        seen.add(sha);
      }
    }
    expect(seen.size === total);
    await click("clear");
    expect(state() === "idle");
    empty();
  }
}
