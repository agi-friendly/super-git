(() => {
  // Neither a checkout path nor an arbitrary page offset can be passed to
  // native history. A continuation always spends a ticket from this window.
  const raw = (name, args) => window.__TAURI_INTERNALS__.invoke(name, args);
  const invoke = window.__managerWrap ? window.__managerWrap(raw) : raw;
  delete window.__managerWrap;
  let pages = new Map(), bookmarksEnabled = false;
  let session, latest = 0, generation = 0;
  let changesGeneration = 0, fetchGeneration = 0, writerGeneration = 0;
  let patchGeneration = 0, historyGeneration = 0;
  let selectedGeneration = 0, selectedTicket, multiEnabled = false;
  let comparisons = 0;
  let singleGeneration = 0, singleReads = 0, singleCounts = 0;
  let followGeneration = 0, followTicket, followSingle = false;
  let followReads = 0, followStats = 0;
  const counters = {tracking:0, branches:0, combined:0, statistics:0, links:0, bookmarks:0, overview:0, preview:0};
  const stop = (panel, generation, owner = session) => invoke("stop_review", {session:owner, generation, panel});
  function query(panel, command, request, signal) {
    if (signal.aborted) return Promise.reject("Cancelled.");
    const generation = ++counters[panel], owner = session;
    const cancel = () => void stop(panel, generation, owner).catch(() => {});
    signal.addEventListener("abort", cancel, {once:true});
    const pending = invoke(command, {session:owner, generation, request});
    // Dismissing an already rendered family review must also revoke the
    // native confirmation, even after the IPC answer has been delivered.
    if (panel === "tracking" && request.kind === "preview") return pending;
    return pending.finally(() => signal.removeEventListener("abort", cancel));
  }
  function ticketAt(offset) {
    const ticket = pages.get(offset)?.ticket;
    if (!ticket) throw Error("Reopen the current log.");
    return ticket;
  }
  function bookmarkRequest(request, forDraft) {
    const invalid = forDraft ? "Choose one commit and review the pinned draft."
      : "Choose one commit in the current log or reopen Bookmarks.";
    function fields(object, ...keys) {
      if (!object || typeof object !== "object" || Array.isArray(object) ||
          Reflect.ownKeys(object).length !== keys.length ||
          !keys.every(key => Object.prototype.hasOwnProperty.call(object, key))) throw Error(invalid);
    }
    const {kind, revision, id} = request ?? {};
    if (forDraft) {
      switch (kind) {
        case "pins": fields(request, "kind"); return {kind};
        case "attach": fields(request, "kind", "revision", "row", "layout", "target", "token"); break;
        case "visitPin": fields(request, "kind", "revision", "row", "layout", "target", "token", "id"); break;
        case "removePin": fields(request, "kind", "revision", "id"); break;
        default: throw Error(invalid);
      }
    } else {
      switch (kind) {
        case "list": fields(request, "kind"); return {kind};
        case "save": fields(request, "kind", "revision", "row"); break;
        case "visit": fields(request, "kind", "revision", "row", "id"); break;
        case "retention":
          fields(request, "kind", "revision", "row", "id", "duration", "setDefault");
          break;
        case "remove": fields(request, "kind", "revision", "id"); break;
        default: throw Error(invalid);
      }
    }
    if (!Number.isSafeInteger(revision) || revision < 0) throw Error(invalid);
    const uuid = /^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/;
    if (kind !== "save" && kind !== "attach" && (typeof id !== "string" || !uuid.test(id))) throw Error(invalid);
    if (kind === "remove" || kind === "removePin") return {kind, revision, id};
    const position = request.row;
    fields(position, "offset", "row");
    const {offset, row} = position;
    if (!Number.isSafeInteger(offset) || offset < 0 || offset % 100 ||
        !Number.isInteger(row) || row < 0 || row >= 100) throw Error(invalid);
    // A tail page may have fewer than 100 commits. Only a native ticket
    // paired with an actual row can identify a commit for a bookmark action.
    const ticket = ticketAt(offset);
    if (typeof ticket !== "string" || row >= pages.get(offset).count) throw Error(invalid);
    const anchor = {ticket, row};
    if (forDraft) {
      const {layout, target, token} = request;
      if (!Number.isSafeInteger(layout) || layout < 0 ||
          !Number.isInteger(target) || target < 0 || target >= 8192 ||
          typeof token !== "string" || !/^[0-9a-f]{64}$/.test(token)) throw Error(invalid);
      const pin = {kind, revision, row:anchor, layout, target, token};
      return kind === "attach" ? pin : {...pin, id};
    }
    if (kind === "retention") {
      // The native profile owns the clock and expiry, even for explicit edits.
      const {duration, setDefault} = request;
      if (!["24h", "3d", "7d", "30d", "forever"].includes(duration) ||
          typeof setDefault !== "boolean") throw Error(invalid);
      return {kind, revision, id, row:anchor, duration, setDefault};
    }
    return kind === "save" ? {kind, revision, row:anchor} : {kind, revision, id, row:anchor};
  }
  // A newer bookmark or draft pin request supersedes either view's pending reply.
  async function reviewBookmark(request, signal, forDraft) {
    if (!bookmarksEnabled || !session) throw Error("Bookmarks are unavailable in this window.");
    if (signal.aborted) throw Error("Cancelled.");
    const mapped = bookmarkRequest(request, forDraft);
    const owner = session, log = pages;
    const pending = query("bookmarks", "commit_bookmarks", mapped, signal);
    const generation = counters.bookmarks;
    const reply = await pending;
    if (!bookmarksEnabled || signal.aborted || owner !== session || log !== pages ||
        generation !== counters.bookmarks) throw Error("Cancelled.");
    return reply;
  }
  // The normal log can only spend displayed page positions. The older
  // trial keeps its own command and never grants counts to a union.
  function selectionSend(owner, generation) {
    return multiEnabled ?
      selection => invoke("inspect_revision", {session:owner, generation, request:{kind:"union",selection}}) :
      request => invoke("selected_files", {session:owner, generation, request});
  }
  function multiRows(rows) {
    const invalid = "Choose 2–32 different rows in this log.";
    if (!Array.isArray(rows) || rows.length < 2 || rows.length > 32) throw Error(invalid);
    const seen = new Set();
    return rows.map(position => {
      const {offset, row} = position ?? {};
      if (!Number.isSafeInteger(offset) || offset < 0 || offset % 100 || !Number.isInteger(row) ||
          row < 0 || row >= 100 || !pages.has(offset) || row >= pages.get(offset).count ||
          seen.has(offset + row) || Reflect.ownKeys(position).length !== 2) throw Error(invalid);
      seen.add(offset + row);
      return {ticket:ticketAt(offset),row};
    });
  }
  function followRequest(request) {
    const invalid = "Choose 1–32 different rows in the current log.";
    if (request?.kind === "follow") {
      if (multiEnabled) return {kind:"follow",rows:multiRows(request.rows)};
      if (!Array.isArray(request.rows) || !request.rows.length || request.rows.length > 32) throw Error(invalid);
      const rows = [], seen = new Set();
      for (const position of request.rows) {
        const {offset, row} = position ?? {};
        if (!Number.isSafeInteger(offset) || offset < 0 || offset % 100 ||
            !Number.isInteger(row) || row < 0 || row >= 100) throw Error(invalid);
        const key = offset + ":" + row;
        if (seen.has(key)) throw Error(invalid);
        seen.add(key);
        rows.push({ticket:ticketAt(offset), row});
      }
      return {kind:"follow", rows};
    }
    // A floating viewer has its own ticket, even for the same selection.
    const {kind, ticket, row, parent} = request ?? {};
    if (!followTicket || ticket !== followTicket) throw Error(invalid);
    if (kind === "followdiff" && Number.isInteger(row) && row >= 0 && row < 4096) {
      return {kind, ticket, row};
    }
    if (kind === "followstats" && !multiEnabled && followSingle && (parent === null || parent === 1)) {
      return {kind, ticket, parent};
    }
    throw Error(invalid);
  }
  const api = {
    signals(generation, {offset, ...rest}) {
      const request = {...rest, ticket:ticketAt(offset)};
      return invoke("log_signals", {session, generation, request});
    },
    cancelSignals: generation => stop("signals", generation),
    fetchReview: request => invoke("fetch_review", {session, generation: ++fetchGeneration, request}),
    async workHistory(request, signal) {
      if (signal.aborted) throw Error("Cancelled.");
      const generation = ++historyGeneration, owner = session;
      const send = request => invoke("work_history", {session:owner, generation, request});
      const cancel = () => void send({kind:"cancel", dismiss:false}).catch(() => {});
      signal.addEventListener("abort", cancel, {once:true});
      try {
        const reply = await send(request);
        if (owner !== session || signal.aborted || generation !== historyGeneration) throw Error("Cancelled.");
        return reply;
      } finally {
        signal.removeEventListener("abort", cancel);
      }
    },
    closeWorkHistory: () => invoke("work_history", {session, generation:++historyGeneration,
      request:{kind:"cancel",dismiss:true}}),
    writer: request => invoke("write_review", {session, generation: ++writerGeneration, request}),
    preview: (request, signal) => query("preview", "sample_preview", request, signal),
    branches: (request, signal) => query("branches", "manager_branches", request, signal),
    closeBranches: () => invoke("stop_review", {session, generation:++counters.branches, panel:"branches"}),
    track: (request, signal) => query("tracking", "track_family", request, signal),
    overview: (request, signal) => query("overview", "overview_tab", request, signal),
    combined: (request, signal) => query("combined", "combined_history", request, signal),
    bookmarks: (request, signal) => reviewBookmark(request, signal, false),
    draftPins: (request, signal) => reviewBookmark(request, signal, true),
    links(request, signal) {
      if (request.row) {
        const {offset, row} = request.row;
        request = {...request, row:{ticket:ticketAt(offset), row}};
      }
      return query("links", "linked_work", request, signal);
    },
    async selectedFiles(request, signal) {
      if (signal.aborted) return Promise.reject("Cancelled.");
      const generation = ++selectedGeneration, owner = session, ordinary = multiEnabled;
      const send = selectionSend(owner, generation);
      const cancel = () => void send({kind:"cancel", dismiss:false}).catch(() => {});
      if (request.kind === "inspect") {
        selectedTicket = undefined;
        const rows = multiEnabled ? multiRows(request.rows) :
          request.rows.map(({offset, row}) => ({ticket:ticketAt(offset), row}));
        request = {kind:"inspect", rows};
      } else if (request.kind === "diff") {
        if (multiEnabled && (!selectedTicket || selectedTicket !== request.ticket ||
            !Number.isInteger(request.row) || request.row < 0 || request.row >= 4096)) throw Error("Reopen the selection.");
        request = {kind:"diff", ticket:request.ticket, row:request.row};
      } else return Promise.reject("Unknown selection request.");
      signal.addEventListener("abort", cancel, {once:true});
      try {
        const reply = await send(request);
        // The sealed viewer already owns its completion contract.
        if (!ordinary) return reply;
        if (signal.aborted || generation !== selectedGeneration || session !== owner) throw Error("Cancelled.");
        if (request.kind === "inspect" && reply?.kind === "files" && typeof reply.ticket === "string") {
          selectedTicket = reply.ticket;
        }
        return reply;
      } finally {
        signal.removeEventListener("abort", cancel);
      }
    },
    closeSelected() {
      selectedTicket = undefined;
      return selectionSend(session, ++selectedGeneration)({kind:"cancel", dismiss:true});
    },
    async followFiles(request, signal) {
      if (signal.aborted) throw Error("Cancelled.");
      const mapped = followRequest(request);
      const generation = ++followGeneration, owner = session;
      const send = selectionSend(owner, generation);
      const cancel = () => void send({kind:"followcancel", dismiss:false}).catch(() => {});
      if (mapped.kind === "follow") {
        followReads++;
        followTicket = undefined;
      } else if (mapped.kind === "followstats") followStats++;
      else if (mapped.kind === "followdiff") comparisons++;
      signal.addEventListener("abort", cancel, {once:true});
      try {
        const reply = await send(mapped);
        if (signal.aborted || generation !== followGeneration || session !== owner) throw Error("Cancelled.");
        if (mapped.kind === "follow" && reply?.kind === "files" && typeof reply.ticket === "string") {
          followTicket = reply.ticket;
          followSingle = mapped.rows.length === 1;
        }
        return reply;
      } finally {
        signal.removeEventListener("abort", cancel);
      }
    },
    async closeFollow() {
      followTicket = undefined;
      await selectionSend(session, ++followGeneration)({kind:"followcancel", dismiss:true});
    },
    followRequests: () => followReads,
    followStatsRequests: () => followStats,
    followComparisons: () => comparisons,
    // This inspector is independent of the pinned Details viewer. Only a
    // live page can supply the private row ticket for either projection.
    async singleFiles(request, signal) {
      const {offset, row, counts} = request ?? {};
      if (signal.aborted || !request || typeof request !== "object" ||
          Reflect.ownKeys(request).length !== 3 ||
          !["offset","row","counts"].every(key => Object.prototype.hasOwnProperty.call(request, key)) ||
          typeof counts !== "boolean" || !Number.isSafeInteger(offset) || offset < 0 || offset % 100 ||
          !Number.isInteger(row) || row < 0 || row >= 100) throw Error("Choose one displayed commit.");
      const ticket = ticketAt(offset);
      if (row >= pages.get(offset).count) throw Error("Choose one displayed commit.");
      const generation = ++singleGeneration, owner = session;
      const send = request => invoke("inspect_revision", {session:owner, generation, request});
      const cancel = () => void send({kind:"cancelsingle"}).catch(() => {});
      signal.addEventListener("abort", cancel, {once:true});
      if (counts) singleCounts++; else singleReads++;
      try {
        const reply = await send({kind:"single",ticket,row,counts});
        if (signal.aborted || owner !== session || generation !== singleGeneration ||
            pages.get(offset)?.ticket !== ticket) throw Error("Cancelled.");
        return reply;
      } finally {
        signal.removeEventListener("abort", cancel);
      }
    },
    singleReads: () => singleReads,
    singleCounts: () => singleCounts,
    revision(generation, request) {
      if (request.kind === "open") {
        const {offset, ...rest} = request;
        const ticket = pages.get(offset)?.ticket;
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
    closeSealedChanges: () => invoke("stop_review", {session, generation: ++changesGeneration, panel:"sealed"}),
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
      if (session !== key) {
        pages = new Map();
        selectedTicket = followTicket = undefined;
      }
      multiEnabled = info.multi_files === true;
      session = key;
      bookmarksEnabled = info.bookmarks === true;
      return info;
    },
    async read(generation, request) {
      latest = generation;
      const { repo, scope, snapshot, offset, mode } = request;
      const open = mode === "page" && !offset && !snapshot;
      let action;
      if (open) {
        pages = new Map();
        action = {kind: "open", repo, scope};
      } else {
        const kind = mode === "restore" ? "restore" : mode === "oldest" ? "oldest" : mode === "window"
          ? (pages.has(offset + 100) ? "previous" : "newest") : "next";
        const anchor = kind === "previous" ? offset + 100 : kind === "next" ? offset - 100 : pages.keys().next().value;
        const ticket = pages.get(anchor)?.ticket;
        if (!ticket) throw Error("This window needs a fresh log. Reload to continue.");
        action = {kind, ticket};
      }
      const log = pages;
      const reply = await invoke("history", {session, generation, action});
      if (latest === generation && log === pages) {
        const count = Array.isArray(reply.page.commits) ? reply.page.commits.length : 0;
        pages.set(reply.page.offset, {ticket:reply.ticket, count});
      }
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
      const ticket = pages.get(offset - row)?.ticket;
      if (!ticket) return Promise.reject("This position is no longer current.");
      return invoke("remember", {session, ticket, row, first, pixel});
    },
    second: () => invoke("second"),
    report: data => invoke("report", {data})
  };
  Object.defineProperty(window, "sg", {value: Object.freeze(api)});
})();
