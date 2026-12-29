function el(id: string) {
  return document.getElementById(id)!;
}

function button(id: string) {
  return el(id) as HTMLButtonElement;
}

function renderPage(page: View | undefined) {
  const rows = el("rows") as HTMLTableSectionElement;
  rows.replaceChildren();
  el("warnings").replaceChildren();
  el("intro").hidden = !!page;
  el("results").hidden = !page;
  el("head").textContent = page?.head ?? "";
  el("branch").textContent = page ? "HEAD · " + page.branch : "";
  el("count").textContent = page ?
    (page.offset + 1) + "–" + (page.offset + page.commits.length) + " of " + page.total : "";
  button("next").textContent = !page ? "Next page" : page.next === null ? "End of history" :
    "Next " + Math.min(100, page.total - page.next) + " →";
  if (!page) return;
  for (const [index, commit] of page.commits.entries()) {
    const row = rows.insertRow();
    row.insertCell().textContent = String(page.offset + index + 1);
    const sha = row.insertCell();
    sha.textContent = commit.sha.slice(0, 12);
    sha.title = commit.sha;
    const subject = row.insertCell();
    if (commit.parents.length > 1) {
      const badge = document.createElement("span");
      badge.className = "merge";
      badge.textContent = "Merge";
      subject.append(badge);
    }
    const label = document.createElement("span");
    label.className = "subject";
    label.textContent = commit.subject || "(no subject)";
    subject.append(label);
  }
  for (const item of page.warnings) {
    const row = document.createElement("li");
    const warning = document.createElement("span");
    warning.className = "warning";
    warning.textContent = item.locked ? "Unverified · Locked" : "Unverified";
    row.append(item.name, warning);
    el("warnings").append(row);
  }
  el("scroll").scrollTop = 0;
}

function attachReader() {
  let task = Promise.resolve();
  const reader = new ExampleReader(window.__TAURI_INTERNALS__, render);
  const choices: Choice[] = ["main", "linked"];
  function render() {
    for (const choice of choices) {
      button(choice).disabled = !!reader.pending;
      button(choice).setAttribute("aria-pressed", String(choice === reader.page?.choice));
    }
    button("clear").textContent = reader.pending ? "Cancel" : "Clear";
    button("clear").disabled = reader.pending === "clear" || (!reader.pending && !reader.page);
    button("next").disabled = !!reader.pending || reader.page?.next == null;
    el("content").setAttribute("aria-busy", String(!!reader.pending));
    el("status").textContent = reader.status;
    el("status").dataset.state = reader.state;
    if (reader.pending !== "next") renderPage(reader.page);
  }
  for (const choice of choices) button(choice).onclick = () => { task = reader.read(choice); };
  button("next").onclick = () => { task = reader.read(); };
  button("clear").onclick = () => { task = reader.clear(); };
  render();
  return () => task;
}

window.addEventListener("DOMContentLoaded", async () => {
  let check = false;
  let ok = false;
  try {
    const startup = await window.__TAURI_INTERNALS__.invoke("start");
    check = startup.check === true;
    const settled = attachReader();
    if (check) await checkDisplay(settled);
    ok = true;
  } catch {
    el("status").textContent = "Practice unavailable. Reopen the example.";
    el("status").dataset.state = "error";
  }
  if (check) await window.__TAURI_INTERNALS__.invoke("report", { ok });
});
