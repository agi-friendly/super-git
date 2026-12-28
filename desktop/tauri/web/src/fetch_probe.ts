// Interactive transport is unreachable in hidden mode. The launch harness
// independently compares Git fingerprints and records loopback requests.
async function runFetchCheck(app: LogApp) {
  let phase = "start";
  function expect(value: unknown): asserts value {
    if (!value) throw Error();
  }
  async function exercise() {
    const pane = app.fetchReview;
    const before = app.evidence();
    const state = app.workspace;
    expect(app.info.check && app.info.fetch_example && app.info.fetch_review &&
      !app.info.secondary && state && pane && state.tabs.length === 4 && !app.manager?.visible);
    phase = "review";
    const get = (selector: string) => document.querySelector<HTMLButtonElement>(selector)!;
    const groups = () => [...document.querySelectorAll<HTMLElement>("#fetch-groups [data-fetch-group]")];
    const members = () => [...document.querySelectorAll<HTMLElement>("#fetch-groups [data-fetch-repo]")];
    get("#show-fetch").click();
    await pane.settled();
    expect(groups().length === 3 && members().length === 4);
    const linked = groups().find(g => g.querySelectorAll("[data-fetch-repo]").length === 2);
    expect(linked && linked.textContent?.includes("refs/remotes/origin/main") &&
      linked.textContent.includes("refs/remotes/origin/review"));
    const https = linked.textContent.includes("HTTPS");
    expect(https || linked.textContent.includes("Local bare"));
    expect(document.querySelectorAll("[data-fetch-select]").length === 3 &&
      !document.querySelector("[data-fetch-select]:checked") && get("#fetch-request").disabled);
    phase = "choose";
    linked.querySelector<HTMLInputElement>("[data-fetch-select]")!.click();
    expect(!get("#fetch-request").disabled);
    phase = "cancel";
    get("#fetch-request").click();
    await pane.settled();
    expect(get("#fetch-request").disabled && get("#fetch-status").textContent?.includes("Cancelled"));
    get("#fetch-refresh").click();
    await pane.settled();
    expect(members().length === 4 && get("#fetch-request").disabled &&
      !document.querySelector("[data-fetch-select]:checked") && !document.querySelector("[data-fetch-state]"));
    get("#fetch-close").click();
    await pane.settled();
    const after = app.evidence();
    expect(!document.querySelector("#fetch-dialog[open]") && state.target === 0 && state.viewing === 3 &&
      before.active === after.active && before.snapshot === after.snapshot && state === app.workspace);
    return { ok: true, fetch: true, groups: 3, checkouts: 4, cancelled: true, https };
  }
  const result = await exercise().catch(() => ({ ok: false, reason: phase }));
  await window.sg.report(JSON.stringify(result));
}
