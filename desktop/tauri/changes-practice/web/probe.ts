// Exercise the rendered controls and the real native replies. No fixture
// patch is supplied to the UI and no file content leaves the webview.
async function exerciseChanges(status: CheckoutStatus) {
  function expect(value: unknown): asserts value {
    if (!value) throw Error("Practice check failed.");
  }
  function buttons() {
    return [...files.querySelectorAll<HTMLButtonElement>("button.changes-file")];
  }
  function button(name: string, xy: string) {
    const row = status.rows.findIndex(item => item.path.normalize("NFC") === name);
    const item = status.rows[row];
    const control = buttons().find(entry => entry.dataset.row === String(row));
    expect(control && !control.disabled && item.index + item.worktree === xy);
    return control;
  }
  function search(value: string) {
    query.value = value;
    query.dispatchEvent(new Event("input"));
  }
  function show(value: string) {
    filter.value = value;
    filter.dispatchEvent(new Event("change"));
  }
  async function read(control: HTMLButtonElement, version: HTMLButtonElement) {
    expect(!control.disabled);
    control.click();
    expect(!patch.textContent);
    await pending;
    const text = patch.textContent ?? "";
    expect(text && version.getAttribute("aria-pressed") === "true" &&
      !element("notice").classList.contains("warning"));
    return text;
  }

  expect(buttons().length === 8 && files.querySelector("summary")?.textContent === "notes/" &&
    element("target").textContent?.includes(status.head));
  // Reject requests the controls never offer, even if made directly.
  const note = status.rows.findIndex(row => row.index === "?");
  expect(note >= 0);
  const stagedNote: CompareRequest = { snapshot: status.snapshot, row: note, side: "staged" };
  for (const request of [stagedNote, { ...stagedNote, row: status.rows.length },
      { ...stagedNote, snapshot: "previous", side: "unstaged" as const }]) {
    let denied = false;
    try {
      await requestDiff(request);
    } catch (error) {
      denied = error === "This comparison is unavailable.";
    }
    expect(denied);
  }
  const mixed = button("mixed.txt", "MM");
  expect(mixed.textContent?.includes("MM"));
  const first = await read(mixed, staged);
  expect(first.includes("-A0\n+A1") && !first.includes("A2") && !first.includes("B1"));
  const second = await read(unstaged, unstaged);
  expect(second.includes("-A1\n+A2") && second.includes("-B0\n+B1") && !second.includes("A0"));
  layout.click();
  expect(!files.querySelector("details") && patch.textContent === second);
  show("staged");
  expect(buttons().length === 3 && !patch.textContent);
  const rename = await read(button("after.txt", "R "), staged);
  expect(unstaged.disabled && element("path").textContent === "before.txt → after.txt" &&
    rename.includes("rename from before.txt") && rename.includes("rename to after.txt"));
  expect((await read(button("staged.txt", "M "), staged)).includes("+staged after"));
  show("unstaged");
  expect(buttons().length === 6);
  expect((await read(button("mixed.txt", "MM"), unstaged)) === second);
  expect((await read(button("binary.bin", " M"), unstaged)).includes("Binary") && staged.disabled);
  expect((await read(button("delete.txt", " D"), unstaged)).includes("-delete me"));
  expect((await read(button("crlf.txt", " M"), unstaged)).includes("+line after"));
  expect((await read(button("unstaged.txt", " M"), unstaged)).includes("+unstaged after"));
  search("한글".normalize("NFD"));
  expect(buttons().length === 1);
  const korean = button("notes/한글 문서.txt", "??");
  expect(korean.textContent?.normalize("NFC").includes("notes/한글 문서.txt"));
  expect((await read(korean, unstaged)).normalize("NFC").includes("새 문서") && staged.disabled);
  // Filter out the selected row while its worker response is still in transit.
  korean.click();
  search("clean.txt");
  await pending;
  expect(!patch.textContent && !buttons().length && staged.disabled && unstaged.disabled);
}
