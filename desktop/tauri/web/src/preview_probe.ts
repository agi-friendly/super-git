// Manager Practice runs this after saving the Map draft. Use the actual
// dialog, worker and patches, with no clipboard access or input injection.
async function checkPreview(app: LogApp) {
  function expect(ok: unknown, step: string): asserts ok {
    if (!ok) throw Error("Preview check failed · " + step);
  }
  function control<T extends HTMLElement = HTMLElement>(selector: string) {
    const node = document.querySelector<T>(selector);
    expect(node && !node.matches(":disabled") && !node.closest("[hidden],[inert]"), selector);
    return node;
  }
  const workspace = app.workspace;
  const map = workspace?.entries.find(entry => entry.name === "Map 1k");
  const changes = app.changes;
  const before = app.evidence();
  expect(app.info.check && app.info.sample_changes && !app.info.secondary && changes && workspace && map &&
    workspace.target === map.id && workspace.viewing === map.id &&
    app.history.offset + app.history.active === 995, "pinned Map");
  const head = app.history.head;
  const tabs = JSON.stringify([workspace.tabs, workspace.spaces]);

  const click = async (selector: string) => {
    control(selector).click();
    await changes.settled();
  };
  function text(selector: string) {
    return control(selector).textContent ?? "";
  }
  const review = "#preview-read";
  const working = "#preview-working";
  const staged = "#preview-staged";
  const mixed = '.preview-files label[title="map.txt"] input';
  const folder = '.preview-files label[title="notes/"] input';
  await click("#show-changes");
  await click('.changes-file[title^="map.txt ·"]');
  const original = text(".changes-patch");
  await click("#show-preview");
  expect(head && text(".preview-target").includes(head) &&
    control(staged).getAttribute("aria-pressed") === "true" &&
    ui<HTMLButtonElement>("preview-read").disabled, "empty staged picks");
  await click(mixed);
  await click(review);
  const included = text(".preview-patch");
  const message = "  길 안내\n<draft> · " + "한글".normalize("NFD") + "\n";
  expect(included.includes("-journey\n+Staged trail\n") && !included.includes("Working trail") &&
    text(".preview-included").includes("map.txt") && text(".preview-kept").includes("guide.md") &&
    text(".preview-excluded").includes("map.txt") &&
    text(".preview-excluded").normalize("NFC").includes("notes/길 안내.txt") &&
    text(".preview-excluded-patch").includes("-Staged trail\n+Working trail\n") &&
    text(".preview-message") === message && !document.querySelector(".preview-message draft"),
    "staged subset, working edits and exact draft");
  await click(working);
  expect(ui<HTMLButtonElement>("preview-read").disabled && !text(".preview-result"),
    "working starts independently");
  await click(folder);
  expect(control<HTMLInputElement>(".preview-folder input").checked &&
    control<HTMLInputElement>(".preview-files input").indeterminate, "folder selection");
  await click(mixed);
  await click(review);
  const proposed = text(".preview-patch");
  expect(proposed.includes("-Staged trail\n+Working trail\n") && !proposed.includes("-journey") &&
    proposed.includes("+A note\n") && text(".preview-overwrite").includes("map.txt") &&
    text(".preview-kept").includes("guide.md") && !document.querySelector(".preview-message"),
    "proposed index, overwrite and unrelated staged files");
  await click(staged);
  expect(control<HTMLInputElement>(mixed).checked && !text(".preview-result"), "independent staged choice");
  control(review).click();
  await click("#preview-stop");
  expect(!text(".preview-result") && text(".preview-status").includes("cancelled"), "late result");
  await click(review);
  expect(text(".preview-patch") === included && text(".preview-message") === message,
    "unchanged staged preview and draft after cancellation");
  await click("#preview-close");
  await click("#show-preview");
  expect(!control<HTMLInputElement>(mixed).checked && !text(".preview-result"), "picks are temporary");
  await click("#preview-close");
  expect(text(".changes-patch") === original && original.includes("+Staged trail"), "prior file comparison");
  await click("#hide-changes");
  await app.settled();
  // A different family is being viewed. File selection still belongs
  // exclusively to the pin and must not replace either reading position.
  const sibling = workspace.entries.find(row => !row.main && workspace.tabs.includes(row.id));
  expect(sibling, "second checkout");
  control('button[data-repo="' + sibling.id + '"]').click();
  await app.settled();
  const away = app.evidence();
  expect(away.repo === sibling.id && app.workspace?.target === map.id, "different viewing tab");
  await click("#show-changes");
  await click("#show-preview");
  await click(mixed);
  await click(review);
  expect(text(".preview-patch") === included && text(".preview-target").includes(head) &&
    text(".preview-message") === message, "checked pin while viewing a sibling");
  await click("#preview-close");
  await click("#hide-changes");
  await app.settled();
  expect(app.evidence().active === away.active && app.evidence().snapshot === away.snapshot, "other history retained");
  control('button[data-repo="' + map.id + '"]').click();
  await app.settled();
  const after = app.evidence();
  expect(!after.error && app.workspace?.target === map.id && app.workspace.viewing === map.id &&
    JSON.stringify([app.workspace.tabs, app.workspace.spaces]) === tabs &&
    after.active === before.active && after.first === before.first &&
    JSON.stringify(after.selected) === JSON.stringify(before.selected) &&
    Math.abs(after.pixel - before.pixel) * devicePixelRatio <= 1, "reading point, work target and spaces");
}
