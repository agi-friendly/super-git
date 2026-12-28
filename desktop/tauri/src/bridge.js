(() => {
  // Neither a checkout path nor an arbitrary page offset can be passed to
  // native history. A continuation always spends a ticket from this window.
  const invoke = (name, args) => window.__TAURI_INTERNALS__.invoke(name, args);
  const pages = new Map();
  let session, latest = 0, generation = 0;
  let changesGeneration = 0, fetchGeneration = 0, writerGeneration = 0;
  let patchGeneration = 0;
  let selectedGeneration = 0;
  const counters = {tracking:0, combined:0, statistics:0, links:0, overview:0, preview:0};
  const stop = (panel, generation) => invoke("stop_review", {session, generation, panel});
  function query(panel, command, request, signal) {
    if (signal.aborted) return Promise.reject("Cancelled.");
    const generation = ++counters[panel];
    const cancel = () => void stop(panel, generation).catch(() => {});
    signal.addEventListener("abort", cancel, {once:true});
    const pending = invoke(command, {session, generation, request});
    // Dismissing an already rendered family review must also revoke the
    // native confirmation, even after the IPC answer has been delivered.
    if (panel === "tracking" && request.kind === "preview") return pending;
    return pending.finally(() => signal.removeEventListener("abort", cancel));
  }
  function ticketAt(offset) {
    const ticket = pages.get(offset);
    if (!ticket) throw Error("Reopen the current log.");
    return ticket;
  }
  const api = {
    signals(generation, {offset, ...rest}) {
      const request = {...rest, ticket:ticketAt(offset)};
      return invoke("log_signals", {session, generation, request});
    },
    cancelSignals: generation => stop("signals", generation),
    fetchReview: request => invoke("fetch_review", {session, generation: ++fetchGeneration, request}),
    writer: request => invoke("write_review", {session, generation: ++writerGeneration, request}),
    preview: (request, signal) => query("preview", "sample_preview", request, signal),
    track: (request, signal) => query("tracking", "track_family", request, signal),
    overview: (request, signal) => query("overview", "overview_tab", request, signal),
    combined: (request, signal) => query("combined", "combined_history", request, signal),
    links(request, signal) {
      if (request.row) {
        const {offset, row} = request.row;
        request = {...request, row:{ticket:ticketAt(offset), row}};
      }
      return query("links", "linked_work", request, signal);
    },
    selectedFiles(request, signal) {
      if (signal.aborted) return Promise.reject("Cancelled.");
      const generation = ++selectedGeneration;
      const send = request => invoke("selected_files", {session, generation, request});
      const cancel = () => void send({kind:"cancel", dismiss:false}).catch(() => {});
      if (request.kind === "inspect") {
        const rows = request.rows.map(({offset, row}) => ({ticket:ticketAt(offset), row}));
        request = {kind:"inspect", rows};
      }
      signal.addEventListener("abort", cancel, {once:true});
      return send(request).finally(() => signal.removeEventListener("abort", cancel));
    },
    closeSelected: () => invoke("selected_files", {session, generation: ++selectedGeneration,
      request:{kind:"cancel", dismiss:true}}),
    revision(generation, request) {
      if (request.kind === "open") {
        const {offset, ...rest} = request;
        const ticket = pages.get(offset);
        if (!ticket) return Promise.reject("Reopen the selected row.");
        request = {...rest, ticket};
      }
      return invoke("inspect_revision", {session, generation, request});
    },
    cancelRevision: generation => invoke("cancel_panel", {session, generation, changes:false}),
    patch: request => invoke("committed_patch", {session, generation: ++patchGeneration, request}),
    // Read-only diagnostic for the hidden launch check, scoped to this webview.
    statisticsRequests: () => counters.statistics,
    statistics: (request, signal) => query("statistics", "file_statistics", request, signal),
    changes(request, signal) {
      if (signal.aborted) return Promise.reject("Canceled");
      const generation = ++changesGeneration;
      const cancel = () => void invoke("cancel_panel", {session, generation, changes:true}).catch(() => {});
      signal.addEventListener("abort", cancel, {once:true});
      return invoke("inspect_changes", {session, generation, request})
        .finally(() => signal.removeEventListener("abort", cancel));
    },
    async info() {
      const { key, ...info } = await invoke("catalog");
      session = key;
      return info;
    },
    async read(generation, request) {
      latest = generation;
      const { repo, scope, snapshot, offset, mode } = request;
      const open = mode === "page" && !offset && !snapshot;
      let action;
      if (open) {
        pages.clear();
        action = {kind: "open", repo, scope};
      } else {
        const kind = mode === "restore" ? "restore" : mode === "oldest" ? "oldest" : mode === "window"
          ? (pages.has(offset + 100) ? "previous" : "newest") : "next";
        const anchor = kind === "previous" ? offset + 100 : kind === "next" ? offset - 100 : pages.keys().next().value;
        const ticket = pages.get(anchor);
        if (!ticket) throw Error("This window needs a fresh log. Reload to continue.");
        action = {kind, ticket};
      }
      const reply = await invoke("history", {session, generation, action});
      if (latest === generation) pages.set(reply.page.offset, reply.ticket);
      return reply.page;
    },
    cancel(generation) {
      if (latest === generation) latest = 0;
      return invoke("cancel", {session, generation});
    },
    saveColumns: layout => invoke("save_columns", {session, layout}),
    draft: request => invoke("draft", {session, request}),
    organize: (revision, request) => invoke("organize", {session, revision, request, generation: ++generation}),
    dismiss: () => invoke("dismiss", {session, generation: ++generation}),
    remember: (offset, first, pixel) => {
      const row = offset % 100;
      const ticket = pages.get(offset - row);
      if (!ticket) return Promise.reject("This position is no longer current.");
      return invoke("remember", {session, ticket, row, first, pixel});
    },
    second: () => invoke("second"),
    report: data => invoke("report", {data})
  };
  Object.defineProperty(window, "sg", {value: Object.freeze(api)});
})();
