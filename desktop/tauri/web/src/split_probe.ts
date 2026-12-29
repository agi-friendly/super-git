// Standard Manager Practice only. File History offers both merge parents,
// while Commit Details intentionally presents only the first parent's patch.
async function checkSplitInspection(app: LogApp) {
  function expect(ok: unknown, stage: string): asserts ok {
    if (!ok) throw new PatchReaderCheck("Split inspection · " + stage);
  }
  async function scope(name: string) {
    app.scope.value = name;
    expect(!app.scope.disabled && app.scope.value === name, "available reference");
    app.scope.dispatchEvent(new Event("change", { bubbles: true }));
    await app.settled();
    expect(app.history.scope === name && !app.evidence().error, "selected reference");
  }
  async function click(button: HTMLElement | undefined, stage: string) {
    expect(button instanceof HTMLButtonElement && !button.disabled && !button.closest("[hidden],[inert]"), stage);
    button.click();
    await app.revision.settled();
    expect(!ui("revision-alert").textContent, stage);
  }

  const start = app.evidence();
  const layout = () => JSON.stringify([app.workspace?.target, app.workspace?.tabs, app.workspace?.spaces]);
  const saved = layout();
  expect(app.info.check && app.info.practice && !app.info.secondary && start.scope === "HEAD", "role");
  await scope("refs/heads/split-inspection");
  const selected = app.evidence();
  const commit = app.row(0);
  expect(commit && selected.active === commit.sha && commit.parents.length === 2 &&
    commit.parents[0] !== commit.parents[1], "merge");
  await click(ui("revision-files"), "Files");
  const path = "정원 산책로.txt";
  const item = [...ui("revision-list").querySelectorAll<HTMLButtonElement>("[data-revision-entry]")]
    .find(row => row.querySelector("bdi")?.textContent === path);
  await click(item, "committed path");
  await click(ui("revision-history"), "File History");

  const edges = [...ui("revision-edges").querySelectorAll<HTMLButtonElement>("[data-revision-edge]")];
  const comparisons = [];
  for (const [index, parent] of commit.parents.entries()) {
    const edge = edges[index];
    const label = parent + " → " + commit.sha;
    expect(edge?.title === label && edge.querySelector("bdi")?.textContent === path &&
      edge.querySelector("strong")?.textContent?.includes("Parent " + (index + 1) + "/2"), "parent");
    const stale = ui("revision-comparison").querySelector<HTMLButtonElement>(".patch-split");
    const previous = app.revision["ticket"];
    await click(edge, "comparison");
    const ticket = app.revision["ticket"];
    const pre = ui("revision-diff");
    const raw = pre.textContent;
    expect(ticket && ticket !== previous && edge.getAttribute("aria-pressed") === "true" &&
      ui("revision-source").textContent?.endsWith("(#" + start.repo + ") · " + selected.scope + " · " + commit.sha) &&
      raw && raw.startsWith(label + "\ndiff --git "), "verified source");
    expect(pre.querySelectorAll('[data-kind="hunk"]').length === 2 &&
      pre.querySelectorAll('[data-kind="note"]').length === 2 && pre.querySelector('[data-crlf="true"]'),
      "two hunks, CRLF and missing final LF");
    const numbers = [...pre.querySelectorAll<HTMLElement>('[data-kind="remove"],[data-kind="add"],[data-kind="context"]')]
      .map(row => [Number(row.dataset.old) || null, Number(row.dataset.new) || null]);
    if (index) {
      expect(stale && !stale.isConnected, "previous parent detached");
      stale.click();
      expect(pre.parentElement?.dataset.mode === "unified", "late old control ignored");
    }
    checkSplitPatch(pre);
    expect(app.revision["ticket"] === ticket && pre.textContent === raw &&
      JSON.stringify(app.evidence()) === JSON.stringify(selected) && layout() === saved, "local navigation");
    const bytes = new TextEncoder().encode(raw.slice(label.length + 1));
    // A custom webview origin may not offer Web Crypto. The independent
    // Git oracle still checks every gutter and both endpoints in that case.
    const sha256 = crypto.subtle ? Array.from(new Uint8Array(await crypto.subtle.digest("SHA-256", bytes)),
      byte => byte.toString(16).padStart(2, "0")).join("") : null;
    comparisons.push({ parent, numbers, bytes: bytes.length, sha256 });
  }
  await click(ui("revision-close"), "close");
  await scope(start.scope);
  expect(JSON.stringify(app.evidence()) === JSON.stringify(start) && layout() === saved, "restore HEAD");
  return { commit: commit.sha, comparisons };
}
