// Exercise the packaged controls against the same snapshot as an ordinary launch.
// No branch metadata is included in the one-bit result sent back to the host.
function checkDisplay(snapshot: Snapshot): void {
  const expect = (condition: boolean) => {
    if (!condition) throw Error("Practice display check failed.");
  };
  const body = el("rows") as HTMLTableSectionElement;
  const search = el("search") as HTMLInputElement;
  const query = (value: string) => {
    search.value = value;
    search.dispatchEvent(new Event("input"));
  };
  const expected = snapshot.rows;
  const checkCount = (count: number) => {
    expect(body.rows.length === count && el("count").textContent === count + " of " + expected.length);
  };
  const chronological = (column: "committedAt" | "authoredAt", ascending: boolean) => {
    const dates = [...body.rows].map(row => Date.parse(row.querySelector<HTMLElement>("." + column)!.title));
    expect(dates.every((time, i) => Number.isFinite(time) &&
      (i === 0 || (ascending ? time >= dates[i - 1] : time <= dates[i - 1]))));
    expect(dates[0] !== dates[dates.length - 1]);
  };
  expect(expected.length > 100);
  checkCount(expected.length);
  chronological("committedAt", false);
  el("committedAt").querySelector("button")!.click();
  chronological("committedAt", true);
  el("authoredAt").querySelector("button")!.click();
  chronological("authoredAt", false);
  el("authoredAt").querySelector("button")!.click();
  chronological("authoredAt", true);

  el("branches").click();
  checkCount(expected.filter(row => row.branch).length);
  expect(![...body.rows].some(row => row.querySelector(".branch")!.textContent === "Detached HEAD"));
  el("worktrees").click();
  const worktrees = expected.filter(row => row.path !== null);
  checkCount(worktrees.length);
  for (const item of worktrees) {
    const row = [...body.rows].find(tr => tr.querySelector<HTMLElement>(".path")!.title === item.path)!;
    row.click();
    const details = [...el("details").querySelectorAll("dd")].map(dd => dd.textContent);
    expect(item.path !== null && details.includes(item.path) && details.includes(item.sha) && details.includes(item.subject));
    expect(row.querySelector(".branch")!.textContent === (item.branch || "Detached HEAD"));
    expect(row.querySelector(".subject")!.childElementCount === 0);
    expect(row.querySelector<HTMLElement>(".status")!.dataset.state === item.status);
    if (item.status === "unknown") expect(row.textContent!.includes("Unknown"));
    if (item.status === "unavailable") expect(row.textContent!.includes("Unavailable"));
    if (item.locked) expect(row.textContent!.includes("Locked"));
  }
  const chosen = worktrees.find(row => row.locked)!;
  const locked = [...body.rows].find(row => row.querySelector<HTMLElement>(".path")!.title === chosen.path)!;
  locked.click();
  el("branch").querySelector("button")!.click();
  expect(body.querySelector<HTMLElement>('tr[aria-current=true] .path')!.title === chosen.path);
  el("all").click();
  query("별빛".normalize("NFD"));
  checkCount(1);
  expect(body.rows[0].querySelector(".subject")!.childElementCount === 0);
  query("refs/remotes/origin/main");
  checkCount(1);
  const target = expected.find(row => !row.branch) ?? expected[0];
  query(target.sha.toUpperCase());
  checkCount(expected.filter(row => row.sha === target.sha).length);
  query("No SHA can match this value " + target.sha);
  checkCount(0);
  expect(el("details").childElementCount === 0 && !el("empty").hidden);
  query("");
  checkCount(expected.length);
}
