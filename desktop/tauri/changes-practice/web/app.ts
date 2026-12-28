interface Window {
  __TAURI_INTERNALS__: {
    invoke(command: "status"): Promise<CheckoutStatus>;
    invoke(command: "compare", request: CompareRequest): Promise<Comparison>;
    invoke(command: "report", result: { ok: boolean }): Promise<void>;
  };
}

function element<T extends HTMLElement = HTMLElement>(id: string): T {
  return document.getElementById(id) as T;
}

const refresh = element<HTMLButtonElement>("refresh");
const filter = element<HTMLSelectElement>("filter");
const query = element<HTMLInputElement>("query");
const layout = element<HTMLButtonElement>("layout");
const staged = element<HTMLButtonElement>("staged");
const unstaged = element<HTMLButtonElement>("unstaged");
const files = element("files");
const patch = element("patch");
const comparison = new Comparisons();
let list: CheckoutStatus | undefined;
let selected: number | undefined;
let tree = true;
let pending = Promise.resolve();

function notice(text: string, warning = false) {
  element("notice").classList.toggle("warning", warning);
  element("notice").textContent = text;
}

function clearSelection() {
  comparison.clear();
  selected = undefined;
  element("path").textContent = patch.textContent = "";
  for (const button of [staged, unstaged]) {
    button.disabled = true;
    button.setAttribute("aria-pressed", "false");
  }
}

function requestDiff(request: CompareRequest) {
  return window.__TAURI_INTERNALS__.invoke("compare", request);
}

function unavailable() {
  list = undefined;
  clearSelection();
  files.replaceChildren();
  element("count").textContent = element("target").textContent = element("target").title = "";
  refresh.disabled = query.disabled = filter.disabled = layout.disabled = true;
  notice("Status unknown. Reopen Changes Practice to verify a fresh sample.", true);
}

function compare(row: number, side: Side) {
  const file = list?.rows[row];
  if (!list || !file || !hasSide(file, side)) return;
  selected = row;
  for (const button of files.querySelectorAll<HTMLButtonElement>("button")) {
    button.setAttribute("aria-current", String(button.dataset.row === String(row)));
  }
  element("path").textContent = fileTitle(file);
  staged.disabled = !hasSide(file, "staged");
  unstaged.disabled = !hasSide(file, "unstaged");
  staged.setAttribute("aria-pressed", String(side === "staged"));
  unstaged.setAttribute("aria-pressed", String(side === "unstaged"));
  patch.textContent = "";
  notice("Verifying the selected version…");
  pending = comparison.read({ snapshot: list.snapshot, row, side },
    requestDiff, text => {
      if (text === null) {
        unavailable();
        return;
      }
      patch.textContent = text;
      patch.scrollTop = patch.scrollLeft = 0;
      notice("Read-only comparison at the time of inspection.");
    });
}

function renderFiles() {
  if (!list) return;
  const fragment = document.createDocumentFragment();
  const folders = new Map<string, HTMLDetailsElement>();
  let shown = 0;
  let selectedVisible = false;
  list.rows.forEach((file, row) => {
    if (!matches(file, filter.value, query.value)) return;
    shown++;
    selectedVisible ||= row === selected;
    let parent: DocumentFragment | HTMLDetailsElement = fragment;
    const parts = file.path.split("/");
    let prefix = "";
    while (tree && parts.length > 1 && parts.length <= 16) {
      const name = parts.shift()!;
      prefix += name + "/";
      let folder = folders.get(prefix);
      if (!folder) {
        folder = document.createElement("details");
        folder.open = true;
        const summary = document.createElement("summary");
        summary.textContent = pathLabel(name) + "/";
        folder.append(summary);
        parent.append(folder);
        folders.set(prefix, folder);
      }
      parent = folder;
    }
    const button = document.createElement("button");
    button.type = "button";
    button.className = "changes-file";
    button.dataset.row = String(row);
    button.title = fileTitle(file) + " · " + stateLabel(file) + " · Git [" + file.index + file.worktree + "]";
    button.setAttribute("aria-label", button.title);
    button.setAttribute("aria-current", String(row === selected));
    const name = document.createElement("span");
    name.className = "changes-name";
    name.textContent = pathLabel(parts.join("/"));
    const badge = document.createElement("span");
    badge.className = "changes-state";
    badge.textContent = stateLabel(file);
    button.append(name, badge);
    button.onclick = () => compare(row, filter.value === "unstaged" || !hasSide(file, "staged")
      ? "unstaged" : "staged");
    parent.append(button);
  });
  files.replaceChildren(fragment);
  element("count").textContent = shown + " / " + list.rows.length;
  if (!selectedVisible) {
    clearSelection();
    notice(shown ? "Select a changed file to compare its versions." : "No matching paths.");
  }
}

async function loadStatus() {
  if (refresh.disabled) return;
  refresh.disabled = query.disabled = filter.disabled = layout.disabled = true;
  list = undefined;
  clearSelection();
  files.replaceChildren();
  element("count").textContent = element("target").textContent = element("target").title = "";
  notice("Verifying practice checkout…");
  let check = false;
  let ok = false;
  try {
    const result = await window.__TAURI_INTERNALS__.invoke("status");
    check = result.check === true;
    if (!validStatus(result)) throw Error();
    list = result;
    element("target").textContent = element("target").title = result.branch + " · HEAD " + result.head;
    query.disabled = filter.disabled = layout.disabled = false;
    renderFiles();
    if (check) await exerciseChanges(result);
    ok = true;
  } catch {
    unavailable();
  } finally {
    refresh.disabled = !list;
  }
  // A failed first status has no role bit. Only a hidden check may
  // consume this failure signal or exit. Visible windows reject it.
  if (check || !ok) {
    await window.__TAURI_INTERNALS__.invoke("report", { ok }).catch(() => {});
  }
}

refresh.onclick = () => void loadStatus();
query.oninput = event => {
  if (!(event instanceof InputEvent && event.isComposing)) renderFiles();
};
query.addEventListener("compositionend", renderFiles);
filter.onchange = () => { clearSelection(); renderFiles(); };
layout.onclick = () => {
  tree = !tree;
  layout.textContent = tree ? "Flat list" : "File tree";
  renderFiles();
};
staged.onclick = () => { if (selected !== undefined) compare(selected, "staged"); };
unstaged.onclick = () => { if (selected !== undefined) compare(selected, "unstaged"); };
files.onkeydown = event => {
  if (!(event.target instanceof HTMLButtonElement) || event.isComposing || event.keyCode === 229 ||
      event.altKey || event.ctrlKey || event.metaKey || event.shiftKey ||
      (event.key !== "ArrowUp" && event.key !== "ArrowDown")) return;
  const buttons = [...files.querySelectorAll("button")].filter(button => !button.closest("details:not([open])"));
  const next = buttons[buttons.indexOf(event.target) + (event.key === "ArrowUp" ? -1 : 1)];
  event.preventDefault();
  if (next) {
    next.focus();
    next.click();
  }
};

void loadStatus();
