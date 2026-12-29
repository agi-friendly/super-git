function ui<T extends HTMLElement = HTMLElement>(id: string): T {
  return document.getElementById(id) as T;
}

function describe(element: HTMLElement, text: string) {
  element.textContent = text;
  element.title = text;
}

function showFailure(message: string) {
  ui("failure").hidden = !message;
  ui("error").textContent = message;
}

function refLabel(ref: Reference): string {
  const name = ref.name.replace(/^refs\/(heads|tags|remotes)\//, "");
  return ref.kind === "tag" ? "tag: " + name : name;
}

function refDescription(ref: Reference): string {
  const target = ref.symbolic ? " → " + ref.symbolic : "";
  const peel = ref.tip && ref.tip !== ref.object ? " → " + ref.tip : "";
  return ref.name + target + " · " + ref.object + peel;
}

class LogApp {
  readonly scroll = ui("scroll");
  readonly history = new LogHistory(
    top => this.render(top),
    () => this.scroll.scrollTop,
    () => this.scroll.clientHeight,
  );
  readonly grid = ui("history");
  readonly search = ui<HTMLInputElement>("search");
  readonly scope = ui<HTMLSelectElement>("scope");
  private readonly space = ui("space");
  private readonly height = 30;
  private readonly visible = new Map<number, HTMLElement>();
  private readonly labels = new Map<string, Reference[]>();
  private readonly composing: () => boolean;
  private readonly palette?: ActionPalette;
  private lastRefs?: Reference[];
  private lastScroll = 0;
  private query = "";
  private matches = new Set<number>();
  private matchedRows?: Commit[];
  private matchedQuery = "";
  private auxiliaryError = "";
  action: Promise<void> = Promise.resolve();
  readonly manager: RepoManager | null;
  readonly columns: LogColumns;
  readonly signals: LogSignals;
  readonly overview: OverviewPane;
  readonly fetchReview: FetchReview | null;
  readonly workHistory: WorkHistory | null;
  readonly combined: CombinedPane | null;
  readonly links: LinkedWork | null;
  readonly bookmarks?: CommitBookmarks;
  readonly draftPins?: DraftPins;
  private readonly heads?: WorktreeHeads;
  private destination: WorkspaceSnapshot | null = null;
  readonly draft: DraftEditor | null;
  private columnError = "";
  readonly revision = new RevisionPanel(this.history, (event, message) => this.columns.copyMessage(event, message),
    this.info.patch_export, this.info.file_statistics, this.info.selected_files, !this.info.sealed_changes,
    supportsActionPalette(this.info) ? (selection, files) => this.columns.reviewFiles(selection, files) : undefined,
    !this.info.secondary && supportsActionPalette(this.info), this.info.single_files);
  readonly selectedFiles = this.info.selected_files ? new SelectedFiles(this.history) : null;
  readonly ordinarySelected = this.info.multi_files ? new SelectedFiles(this.history, true) : null;
  readonly quickLook: LogPreview | null;
  readonly following: FollowChanges | null;
  readonly singleFollow: SingleFollow | null;
  readonly changes: ChangesPane | null;
  workspace: WorkspaceSnapshot | null;
  private proposal: CatalogProposal | null = null;
  private finder: FinderReview | null = null;
  private managerJob = 0;
  private lastPlace = "";
  readonly refPicker = new RefPicker(this.history);
  private saving = Promise.resolve();
  private scrollSave?: number;
  private saveError = "";

  constructor(readonly info: AppInfo) {
    const trial = info.stage_trial ?? undefined;
    if (trial !== undefined && ((trial !== "A" && trial !== "B") || !info.workspace_writer ||
        !info.workspace || !info.workspace_changes || info.practice || info.secondary || info.sealed_changes ||
        info.sample_changes || info.fetch_example || info.workspace_candidate)) {
      throw Error("Stage Practice requires its own primary workspace.");
    }
    this.composing = bindSearch(this.search, this.grid, () => this.findLocal());
    if (supportsActionPalette(info)) this.palette = new ActionPalette(this.history, this.composing);
    ui("mode").textContent = trial ? "Stage Practice " + trial : info.sealed_changes ? "Work Changes Practice"
      : info.workspace_writer ? "Writer Lab" : info.fetch_example ? "Fetch Practice"
      : info.selected_files ? "Selected Practice" : info.practice ? "Practice" : "Local";
    // The two labs can update their generated fixtures after a native decision.
    if (info.workspace_writer || info.fetch_example) ui("access").textContent = "Examples only";
    ui("second").hidden = info.secondary || info.sealed_changes === true || !!trial;
    if (!info.sealed_changes && !trial) ui("second").onclick = () => this.run(window.sg.second());
    this.workspace = info.workspace;
    this.workHistory = info.workspace_writer && !info.secondary && this.workspace ?
      new WorkHistory(window.sg.workHistory, () => {void window.sg.closeWorkHistory().catch(() => {});}) : null;
    if (this.workHistory) ui("show-changes").before(this.workHistory.button);
    this.quickLook = this.selectedFiles || info.single_files ? new LogPreview(this.history, this.grid, this.revision,
      this.selectedFiles ?? this.ordinarySelected, () => this.composing(), info.check) : null;
    const pinSelection = () => {
      if (this.composing() || !this.quickLook) return;
      this.grid.focus({preventScroll:true});
      this.quickLook.pin();
    };
    this.following = this.selectedFiles ? new FollowChanges(this.history, info.file_statistics, pinSelection) : null;
    this.singleFollow = info.single_files ? new SingleFollow(this.history, pinSelection,
      (sha, index, path, status) => this.revision.openChangedFile(sha, index, path, status), info.multi_files) : null;
    if (this.quickLook) {
      this.grid.setAttribute("aria-keyshortcuts", "Space Escape");
      this.grid.title = "Space pins changed files. Hold for a preview. Escape closes.";
    }
    this.columns = new LogColumns(this.history, {
      workspace: () => this.workspace,
      refs: sha => this.labels.get(sha) ?? [],
      composing: () => this.composing(),
      repaint: () => { this.visible.clear(); this.space.replaceChildren(); this.paint(); },
      save: layout => this.saveColumns(layout),
      details: info.sealed_changes ? undefined : action => this.revision.openDetails(action === "message"),
      pinSingleOnly: !this.selectedFiles && !this.ordinarySelected,
      pinChangedFiles: this.quickLook ? () => this.quickLook?.pin() : undefined,
      // Only the standard Work views receive the extra review action.
      contextPreview: supportsActionPalette(info),
      check: info.check,
    }, this.workspace?.columns);
    if (info.worktree_heads && this.workspace && !info.secondary) this.heads = new WorktreeHeads();
    if (info.bookmarks && this.workspace && !info.secondary && supportsActionPalette(info)) {
      const reveal = (index: number) => {
        this.history.select(index);
        this.reveal(index);
        this.grid.focus({preventScroll:true});
      };
      this.bookmarks = new CommitBookmarks(this.history, () => this.workspace, window.sg.bookmarks, reveal);
      this.draftPins = new DraftPins(this.history, () => this.workspace, window.sg.draftPins, window.sg.draft, reveal);
    }
    this.signals = new LogSignals(this.history, {
      checkpoints: info.native_signals ? "profile" : "off",
      nativeSignals: info.native_signals,
      family: id => this.workspace?.entries.find(entry => entry.id === id)?.family,
      composing: () => this.composing(),
      reveal: index => {
        this.history.select(index);
        this.reveal(index);
        this.grid.focus({preventScroll: true});
      },
    });
    this.fetchReview = info.fetch_review && !info.secondary && info.workspace ?
      new FetchReview(() => this.workspace, window.sg.fetchReview, info.fetch_example) : null;
    if (this.fetchReview) {
      this.fetchReview.button.hidden = true;
      this.fetchReview.button.onclick = () => {
        if (!this.manager?.visible && !this.history.busy && ui("change-view").hidden &&
            !ui<HTMLButtonElement>("manager-toggle").disabled) this.fetchReview?.open();
      };
      ui("show-overview").after(this.fetchReview.button);
    }
    this.overview = new OverviewPane(() => this.workspace, window.sg.overview, info.native_signals);
    ui("show-overview").onclick = () => {
      if (info.sealed_changes || !this.workspace || this.manager?.visible || ui<HTMLButtonElement>("manager-toggle").disabled) return;
      this.overview.open();
    };
    this.combined = this.workspace && !info.sealed_changes ? new CombinedPane(
      () => this.workspace, window.sg.combined, visible => this.combinedMode(visible),
    ) : null;
    if (this.combined) {
      ui("show-combined").onclick = () => {
        if (this.manager?.visible || ui<HTMLButtonElement>("manager-toggle").disabled ||
            this.history.busy || this.composing() || !ui("change-view").hidden) return;
        this.combined?.open();
      };
      ui("manager-toggle").addEventListener("click", () => this.combined?.close(), true);
    }
    this.links = this.workspace && !info.sealed_changes ? new LinkedWork(this.history, async (request, signal) => {
      if (request.kind === "open") {
        this.record();
        await this.saving;
        this.destination = null;
      }
      const result = await window.sg.links(request, signal);
      if (request.kind === "open") this.destination = result.workspace;
      return result.reply;
    }, async () => {
      // The host has committed the actual linked location and reading row
      // together. Do not re-save the old position on a same-tab jump.
      const destination = this.destination;
      this.destination = null;
      if (!destination) throw Error();
      this.workspace = destination;
      this.heads?.reconcile(destination);
      this.manager?.refresh(destination);
      this.follow(destination);
      await this.settled();
    }) : null;
    this.draft = this.workspace && !info.secondary && !trial ?
      new DraftEditor(ui<HTMLDialogElement>("draft-editor"), () => this.workspace, window.sg.draft, this.draftPins) : null;
    ui("show-draft").onclick = () => {
      if (this.manager?.visible || ui<HTMLButtonElement>("manager-toggle").disabled ||
          !ui("change-view").hidden || this.history.busy) return;
      void this.draft?.open();
    };
    const mode = changesMode(info);
    this.changes = mode ? new ChangesPane(ui("change-view"), window.sg.changes,
      () => this.leaveChanges(), () => this.workspace, mode,
      info.workspace_writer && mode === "workspace" && !info.secondary && !info.practice ? window.sg.writer : undefined,
      info.workspace_candidate === true, trial) : null;
    ui("show-changes").setAttribute("aria-keyshortcuts",
      info.sealed_changes ? "Meta+Shift+D Control+Shift+D" : "Meta+Shift+D");
    ui("show-changes").onclick = () => {
      if (!this.changes?.pinned || this.history.busy || this.manager?.visible ||
          ui<HTMLButtonElement>("manager-toggle").disabled || !ui("change-view").hidden) return;
      this.record();
      this.quickLook?.invalidate();
      (this.selectedFiles ?? this.ordinarySelected)?.close();
      this.following?.pause();
      this.singleFollow?.pause();
      document.querySelector("main")!.inert = true;
      ui("repos").inert = true;
      this.bookmarks?.refresh();
      this.draftPins?.refresh();
      ui<HTMLButtonElement>("manager-toggle").disabled = true;
      ui("show-draft").hidden = true;
      ui("show-overview").hidden = true;
      if (this.fetchReview) this.fetchReview.button.hidden = true;
      ui("show-combined").hidden = true;
      ui("status-scope").textContent = trial ? "Stage Practice " + trial + " · Atlas only" :
        mode === "sample" ? "Sample only · pinned target" : "Pinned target only";
      ui("show-changes").hidden = true;
      void this.changes.open();
      ui("hide-changes").focus();
    };
    this.manager = this.workspace ? new RepoManager(this.workspace, this.managerHost()) : null;
    if (!this.manager) for (const repo of info.repos) {
      const tab = document.createElement("button");
      tab.dataset.repo = String(repo.id);
      tab.textContent = repo.name;
      tab.title = repo.available ? repo.name : repo.reason || "Unavailable";
      tab.classList.toggle("unavailable", !repo.available);
      tab.addEventListener("click", () => {
        if (this.history.repo === repo) this.grid.focus({ preventScroll: true });
        else this.open(repo);
      });
      ui("repos").append(tab);
    }
    this.scope.onchange = () => {
      const repo = this.history.repo;
      if (!repo) return;
      const scope = this.scope.value;
      if (!this.workspace) {
        this.open(repo, scope);
        return;
      }
      this.record();
      this.run(this.saving.then(() => {
        if (this.history.repo !== repo || this.scope.value !== scope) return;
        const entry = this.workspace?.entries.find(row => row.id === repo.id);
        const saved = entry?.reading?.scope === scope ? entry.reading :
          entry?.other_scopes.find(hint => hint.scope === scope);
        this.open(repo, scope, saved);
      }));
    };
    ui("reload").onclick = () => {
      if (this.history.repo) this.open(this.history.repo, this.history.scope);
    };
    ui("more").onclick = () => this.findNext();
    ui("oldest").onclick = () => this.navigate("oldest");
    ui("newest").onclick = () => this.navigate("newest");
    ui("back").onclick = () => this.navigate("back");
    ui("cancel").onclick = () => {
      this.history.cancel();
      this.grid.focus({ preventScroll: true });
    };
    this.grid.addEventListener("click", event => {
      const item = (event.target as Element).closest<HTMLElement>(".commit");
      if (!item || this.composing()) return;
      const index = Number(item.dataset.index) - this.history.offset;
      if (item.dataset.sha !== this.history.rows[index]?.sha) return;
      this.grid.focus({ preventScroll: true });
      this.history.select(index, event.shiftKey, event.ctrlKey || event.metaKey);
    });
    this.grid.addEventListener("dblclick", event => {
      const item = (event.target as Element).closest<HTMLElement>(".commit");
      if (info.sealed_changes || !item || this.composing() || this.history.selected.size !== 1 ||
          this.history.rows[this.history.active]?.sha !== item.dataset.sha) return;
      ui("revision-details").click();
    });
    this.grid.addEventListener("keydown", event => this.key(event));
    this.grid.addEventListener("blur", () => this.history.discardMove());
    window.addEventListener("blur", () => this.history.discardMove());
    this.scroll.addEventListener("scroll", () => this.onScroll(), { passive: true });
    this.scroll.addEventListener("wheel", event => {
      // An Oldest jump can land on a single row. At the top, a wheel gesture
      // toward newer history cannot move the scrollbar or fire a scroll event.
      if (event.defaultPrevented || event.ctrlKey || event.metaKey || event.altKey || event.shiftKey ||
          this.composing() || event.deltaY >= 0 || -event.deltaY <= Math.abs(event.deltaX)) return;
      const h = this.history;
      if (this.scroll.scrollTop === 0 && h.hasPrevious && !h.busy && !h.error) this.run(h.previous());
    }, { passive: true });
    window.addEventListener("resize", () => this.paint());
    if (this.selectedFiles || this.singleFollow) new ResizeObserver(() => this.paint()).observe(this.scroll);
  }

  private combinedMode(visible: boolean) {
    document.querySelector("main")!.inert = visible;
    ui("show-combined").setAttribute("aria-pressed", String(visible));
    ui<HTMLButtonElement>("tab-add").disabled = visible;
    if (this.workHistory) this.workHistory.button.hidden = visible;
    if (visible) {
      this.quickLook?.invalidate();
      (this.selectedFiles ?? this.ordinarySelected)?.close();
      this.following?.pause();
      this.singleFollow?.pause();
    } else {
      this.following?.resume();
      this.singleFollow?.resume();
      this.grid.focus({ preventScroll: true });
      this.paint();
    }
    this.updateChanges();
  }

  private leaveChanges() {
    document.querySelector("main")!.inert = false;
    ui("repos").inert = false;
    ui<HTMLButtonElement>("manager-toggle").disabled = false;
    this.updateChanges();
    this.following?.resume();
    this.singleFollow?.resume();
    this.grid.focus({ preventScroll: true });
    this.paint();
  }

  private saveColumns(layout: LogColumnLayout | null) {
    if (!this.workspace) return;
    // Keep rapid resize acknowledgements in user order. A presentation
    // update cannot replace a newer tab, target or draft.
    this.saving = this.saving.then(async () => {
      try {
        const saved = await window.sg.saveColumns(layout);
        if (this.workspace) this.workspace.columns = saved;
        this.columnError = "";
      } catch {
        this.columnError = "Layout not saved. Your previous settings are still on disk.";
      }
      showFailure(this.history.error || this.auxiliaryError || this.saveError || this.columnError);
    });
  }

  private updateChanges() {
    this.bookmarks?.refresh();
    this.draftPins?.refresh();
    const comparing = !!this.combined?.visible;
    ui("show-overview").hidden = comparing || this.info.sealed_changes || !this.workspace?.tabs.length ||
      !!this.manager?.visible || !ui("change-view").hidden;
    if (this.fetchReview) {
      this.fetchReview.button.hidden = ui("show-overview").hidden;
      this.fetchReview.button.disabled = this.history.busy;
    }
    const pair = this.workspace && this.workspace.viewing !== null && this.workspace.target !== null &&
      this.workspace.viewing !== this.workspace.target;
    ui("show-combined").hidden = !this.combined || !pair || !!this.manager?.visible || !ui("change-view").hidden;
    const tab = ui<HTMLButtonElement>("show-combined");
    const available = pair && combinedPair(this.workspace);
    tab.disabled = this.history.busy || !available;
    tab.title = available ? "Compare local HEADs · Viewing #" + this.workspace!.viewing +
      " and Work Target #" + this.workspace!.target + " · independent of the viewed ref" :
      "Choose two available checkouts in Manager.";
    ui("show-draft").hidden = comparing || !this.draft || this.workspace?.target == null || !!this.manager?.visible || !ui("change-view").hidden;
    ui<HTMLButtonElement>("show-draft").disabled = this.history.busy;
    const target = this.changes?.pinned;
    if (ui("change-view").hidden) {
      const blocked = this.info.native_signals && !this.info.practice && !this.info.workspace_changes;
      ui("status-scope").textContent = blocked ? "Changes requires Apple Git and default Git environment" :
        target ? "Working status not checked" : "Working status unavailable";
    }
    ui("show-changes").hidden = comparing || !target || !!this.manager?.visible || !ui("change-view").hidden;
    ui("show-changes").title = target ? "Inspect Work Target #" + target.id + " · " + changeLabel(target.name) : "";
    ui<HTMLButtonElement>("show-changes").disabled = this.history.busy;
  }

  private managerHost(): ManagerHost {
    const update = async (request: OrganizerRequest) => {
      if (!this.workspace) throw new ManagerNotice("This window cannot edit the workspace.");
      if (this.info.stage_trial && request.kind !== "verify" &&
          (request.kind !== "layout" || !["open", "select", "pin"].includes(request.action.kind))) {
        throw new ManagerNotice("Stage Practice keeps the generated layout. View either checkout or pin Atlas.");
      }
      if (this.info.sealed_changes && request.kind !== "verify" &&
          (request.kind !== "layout" || request.action.kind === "forget")) {
        throw new ManagerNotice("Work Changes Practice uses a fixed pair of example checkouts.");
      }
      if (!ui("change-view").hidden) {
        this.changes?.close();
        this.leaveChanges();
      }
      this.combined?.close();
      const job = ++this.managerJob;
      this.record();
      await this.saving;
      if (job !== this.managerJob) throw new ManagerNotice("Review canceled.");
      const before = this.workspace.viewing;
      const reply = await window.sg.organize(this.workspace.revision, request).catch(error => {
        if (job === this.managerJob) this.heads?.reject(request);
        throw new ManagerNotice(typeof error === "string" ? error : "Cannot update the workspace.");
      });
      if (job !== this.managerJob) throw new ManagerNotice("Review canceled.");
      const renew = request.kind === "register" && this.proposal?.items.some(item =>
        request.ids.includes(item.id) && item.reason && item.path === this.workspace?.entries.find(e => e.id === before)?.path);
      this.proposal = reply.proposal;
      this.finder = reply.finder ?? null;
      this.workspace = reply.workspace;
      this.heads?.reconcile(this.workspace, request, before);
      this.columns.refresh();
      this.updateChanges();
      // A layout edit must not reset the current selection, scroll, or search.
      if (renew || before !== this.workspace.viewing || (request.kind === "layout" &&
          (request.action.kind === "open" || request.action.kind === "select") && this.history.error)) {
        this.follow(this.workspace);
      }
      return this.workspace;
    };
    const review = async (request: OrganizerRequest) => {
      await update(request);
      if (!this.proposal) throw new ManagerNotice("Select a folder to start a review.");
      return this.proposal;
    };
    const readOnceMode = mainOnceMode(this.info);
    return {
      heads: this.heads,
      readOnceMode,
      mainOnly: canReadMain(this.info) ? async action => {
        // A saved main-only record changes only the profile revision. Preserve
        // the mounted log, reading hints and the identities of cached rows.
        const state = this.workspace;
        if (!state || !this.manager?.visible || this.proposal || this.finder) throw Error();
        const revision = state.revision;
        const opening = action.kind === "readOnce";
        const allowed = canOpenOnce(readOnceMode, revision);
        // Only the host chooses the ordinary or hidden picker protocol.
        // Neither opening request can carry a path or an approval.
        if (opening) {
          if (!allowed || Object.keys(action).length !== 1) throw Error();
        } else if (!["list", "pick", "register", "forget", "paged", "page"].includes(action.kind)) throw Error();
        const job = ++this.managerJob;
        const current = () => job === this.managerJob && state === this.workspace && revision === state.revision &&
          this.manager?.visible && !this.proposal && !this.finder;
        await this.saving;
        if (!current()) throw Error();
        const reply = await window.sg.organize(revision, { kind: "mainOnly", action: opening
          ? {kind: readOnceMode === "ordinary" ? "openOnce" : "readOnce"} : action });
        const changed = action.kind === "register" || action.kind === "forget";
        const direct = reply.direct;
        if (!current() || reply.workspace.revision !== revision + Number(changed) || !direct ||
            reply.proposal || reply.finder || reply.primary) throw Error();
        if (opening && !mainReply(action, undefined, direct)) throw Error();
        if (direct.temporary && (!allowed || !temporaryItem(direct) ||
            (!opening && action.kind !== "page" && action.kind !== "paged"))) throw Error();
        if (changed) {
          state.revision = reply.workspace.revision;
          if (readOnceMode === "check") document.getElementById("manager-read-once")?.remove();
        }
        return direct;
      } : undefined,
      branches: this.info.manager_branches && this.info.practice && !this.info.secondary
        ? window.sg.branches : undefined,
      tracking: this.info.native_signals && !this.info.workspace_writer ? async (request, signal) => {
        const reply = await window.sg.track(request, signal);
        if (reply.workspace) {
          this.workspace = reply.workspace;
          this.heads?.clear();
        }
        return reply;
      } : undefined,
      action: action => update({kind: "layout", action}),
      leaveCombined: () => this.combined?.suspend(),
      pick: async scan => { await update({kind: "pick", scan}); return this.proposal; },
      more: () => review({kind: "more", token: this.proposal?.token ?? ""}),
      rescan: root => review({kind: "rescan", root}),
      register: ids => update({kind: "register", ids, token: this.proposal?.token ?? ""}),
      remaining: () => this.proposal,
      finder: this.info.direct_finder && !this.info.sealed_changes ? {
        search: async () => { await update({kind: "find"}); return this.finder; },
        more: async token => { await update({kind: "findMore", token}); return this.finder; },
        review: async (token, id) => { await update({kind: "reviewDirect", token, id}); return this.proposal; },
      } : undefined,
      verify: () => update({kind: "verify"}),
      cancel: () => {
        this.managerJob++;
        this.proposal = null;
        this.finder = null;
        return window.sg.dismiss();
      },
      scanAvailable: this.info.scan_available && !this.info.sealed_changes && !this.info.stage_trial,
      fixedExamples: this.info.stage_trial ? "stage" : this.info.sealed_changes ? "changes" :
        this.info.fetch_example ? "fetch" : undefined,
      work: visible => {
        this.bookmarks?.refresh();
        this.draftPins?.refresh();
        if (!visible) { if (this.fetchReview) this.fetchReview.button.hidden = true; ui("show-overview").hidden = true; ui("show-combined").hidden = true; ui("show-changes").hidden = true; ui("show-draft").hidden = true; }
        else this.updateChanges();
        if (!visible) {
          this.quickLook?.invalidate();
          (this.selectedFiles ?? this.ordinarySelected)?.close();
          this.following?.pause();
          this.singleFollow?.pause();
          this.record();
        } else {
          this.following?.resume();
          this.singleFollow?.resume();
          this.grid.focus({ preventScroll: true });
          this.paint();
        }
      },
    };
  }

  private follow(state: WorkspaceSnapshot) {
    const entry = state.entries.find(item => item.id === state.viewing);
    this.lastPlace = "";
    if (!entry) {
      this.history.closeLog();
      this.search.value = this.query = "";
      ui("empty").textContent = "Open a checkout from Manager or the tab picker.";
      ui<HTMLButtonElement>("reload").disabled = true;
      return;
    }
    ui<HTMLButtonElement>("reload").disabled = false;
    const repo = {id: entry.id, name: entry.name, branch: entry.branch, head: null,
      available: true, identity: "checkout-" + entry.id, reason: null};
    this.open(repo, entry.reading?.scope || "HEAD", entry.reading);
  }

  // A webview position is a display hint. The host resolves the row via
  // its own page ticket before writing the SHA to this profile.
  private record() {
    if (this.scrollSave !== undefined) window.clearTimeout(this.scrollSave);
    this.scrollSave = undefined;
    const h = this.history;
    if (!this.workspace || !ui("change-view").hidden || h.busy || h.error || !h.repo || !h.snapshot || h.selected.size !== 1 ||
        h.repo.id !== this.workspace.viewing || !h.rows[h.active]) return;
    const offset = h.offset + h.active;
    const {first, pixel} = this.evidence();
    const place = JSON.stringify([h.repo.id, h.scope, h.snapshot, offset, first, pixel]);
    if (place === this.lastPlace) return;
    this.lastPlace = place;
    const revision = h.revision;
    this.saving = this.saving.then(async () => {
      if (this.lastPlace !== place || h.revision !== revision) return;
      try {
        const saved = await window.sg.remember(offset, first, pixel);
        const entry = this.workspace?.entries.find(row => row.id === h.repo?.id);
        if (entry && h.revision === revision) {
          const all = entry.reading ? [entry.reading, ...entry.other_scopes] : entry.other_scopes;
          entry.other_scopes = all.filter(hint => hint.scope !== saved.scope).slice(0, 31);
          entry.reading = saved;
        }
        this.saveError = "";
      } catch {
        this.lastPlace = "";
        this.saveError = "Could not save your reading position. Check the profile before restarting.";
      }
      showFailure(this.history.error || this.auxiliaryError || this.saveError || this.columnError);
    });
  }

  async start() {
    if (this.workspace) {
      this.follow(this.workspace);
      await this.settled();
      return;
    }
    const repo = this.info.repos[0];
    if (!repo) {
      ui("empty").textContent = "No repository was authorized at launch.";
      ui<HTMLButtonElement>("reload").disabled = true;
      return;
    }
    this.open(repo);
    await this.settled();
  }

  private open(repo: Repository, scope = "HEAD", reading?: WorkspaceReading | null) {
    // A new native Open invalidates the paired cursor, even at the same tip.
    this.combined?.close();
    this.quickLook?.invalidate();
    this.search.value = "";
    this.query = "";
    this.auxiliaryError = "";
    this.grid.focus({ preventScroll: true });
    const observe = this.workspace ? this.heads?.opening(this.workspace, repo.id, () => this.workspace) : undefined;
    this.run(this.history.open(repo, scope, reading, observe));
  }

  private run(action: Promise<void>) {
    this.action = action.catch(() => {
      // Never echo raw bridge failures or executable arguments into the UI.
      this.auxiliaryError = "This action could not finish. Reload the log to try again.";
      showFailure(this.auxiliaryError);
    });
  }

  async settled() {
    await this.manager?.settled();
    let pending: Promise<void>;
    do {
      pending = this.action;
      await pending;
    } while (pending !== this.action);
    this.record();
    await this.saving;
  }

  row(absolute: number): Commit | undefined {
    return this.history.rows[absolute - this.history.offset];
  }

  evidence() {
    const h = this.history;
    return {
      repo: h.repo?.id ?? -1, scope: h.scope, snapshot: h.snapshot || null,
      active: h.rows[h.active]?.sha ?? null, selected: [...h.selected],
      first: h.offset + Math.floor(this.scroll.scrollTop / this.height),
      pixel: this.scroll.scrollTop % this.height,
      loaded: h.rows.length, offset: h.offset, total: h.total,
      matches: this.query ? this.matches.size : null, error: h.error || this.auxiliaryError,
    };
  }

  private navigate(where: "oldest" | "newest" | "back") {
    this.history.discardMove();
    if (this.composing() || this.history.busy) return;
    this.grid.focus({ preventScroll: true });
    this.run(this.history[where]());
  }

  private findLocal() {
    const h = this.history;
    const query = this.search.value.trim();
    if (query === this.query) return;
    this.query = query;
    h.clearSearch();
    this.render();
    const first = this.matches.values().next().value;
    if (first !== undefined) {
      h.select(first);
      this.reveal(first);
      // A native search input update must not start a new Git read.
      this.lastScroll = this.scroll.scrollTop;
    }
  }

  private findNext() {
    if (!this.query || this.composing() || this.history.busy) return;
    this.grid.focus({ preventScroll: true });
    this.run(this.history.search(this.query));
  }

  private key(event: KeyboardEvent) {
    if (event.defaultPrevented || event.isComposing || this.composing() || event.keyCode === 229 ||
        event.key === "Process" || event.altKey) return;
    // A held confirmation or dismissal may have just restored grid focus.
    if (event.repeat && (event.key === "Enter" || event.key === "Escape")) return;
    const h = this.history;
    const shortcut = event.metaKey || event.ctrlKey;
    const changesShortcut = this.info.sealed_changes
      ? event.metaKey !== event.ctrlKey && event.target === this.grid && event.key !== "Process"
      : event.metaKey && !event.ctrlKey;
    if (changesShortcut && event.shiftKey && event.code === "KeyD" &&
        !event.repeat && !ui("show-changes").hidden) {
      event.preventDefault();
      ui("show-changes").click();
      return;
    }
    if (shortcut && event.shiftKey && event.code === "KeyO" && !ui("show-overview").hidden) {
      event.preventDefault();
      ui("show-overview").click();
      return;
    }
    if (this.links && shortcut && event.key.toLowerCase() === "k") {
      event.preventDefault();
      if (event.shiftKey) this.links.open();
      else this.links.mark();
      return;
    }
    if (shortcut && !event.shiftKey && ["a", "d"].includes(event.key.toLowerCase())) {
      if (event.key.toLowerCase() === "a") {
        event.preventDefault();
        h.selectAll();
      } else if (!ui("show-draft").hidden) {
        event.preventDefault();
        ui("show-draft").click();
      }
      return;
    }
    if (!this.info.sealed_changes && event.key === "Enter" && !shortcut && !event.shiftKey && h.selected.size === 1) {
      event.preventDefault();
      ui("revision-details").click();
      return;
    }
    if (event.key === "Escape" && h.busy) {
      event.preventDefault();
      h.cancel();
      return;
    }
    if (event.key === "Escape" && this.query) {
      event.preventDefault();
      this.search.value = "";
      this.findLocal();
      return;
    }
    if (event.key === "F3" && !event.shiftKey) {
      event.preventDefault();
      this.findNext();
      return;
    }
    if (!h.rows.length) return;
    if (event.key === "Home" || event.key === "End" ||
        (shortcut && ["ArrowUp", "ArrowDown"].includes(event.key))) {
      event.preventDefault();
      this.navigate(event.key === "Home" || event.key === "ArrowUp" ? "newest" : "oldest");
      return;
    }
    const page = Math.max(1, Math.floor(this.scroll.clientHeight / this.height) - 1);
    const moves: Record<string, number> = { ArrowDown: 1, ArrowUp: -1, PageDown: page, PageUp: -page };
    const delta = moves[event.key];
    if (!delta || shortcut) return;
    event.preventDefault();
    if (h.active < 0) {
      h.select(Math.floor(this.scroll.scrollTop / this.height));
      return;
    }
    const target = Math.max(0, h.active + delta);
    if ((h.active + delta < 0 && h.hasPrevious) || (target >= h.rows.length && h.hasNext)) {
      const read = h.crossBoundary(delta, event.shiftKey,
        () => document.activeElement === this.grid && !this.composing());
      if (read) this.run(read);
      return;
    }
    const i = Math.min(h.rows.length - 1, target);
    h.select(i, event.shiftKey);
    this.reveal(i);
  }

  private reveal(i: number) {
    this.scroll.scrollTop = this.history.revealTop(i, this.scroll.scrollTop);
    this.paint();
  }

  private onScroll() {
    const grid = this.scroll;
    if (this.workspace) {
      if (this.scrollSave !== undefined) window.clearTimeout(this.scrollSave);
      this.scrollSave = window.setTimeout(() => this.record(), 150);
    }
    const delta = grid.scrollTop - this.lastScroll;
    this.lastScroll = grid.scrollTop;
    this.paint();
    const h = this.history;
    h.scrolled(delta);
    if (h.busy || h.error) return;
    if (delta > 0 && h.hasNext && grid.scrollHeight - grid.scrollTop - grid.clientHeight < 10 * this.height) {
      this.run(h.next());
    } else if (delta < 0 && h.hasPrevious && grid.scrollTop < 10 * this.height) {
      this.run(h.previous());
    }
  }

  private refreshRefs() {
    const h = this.history;
    if (this.lastRefs !== h.refs) {
      this.lastRefs = h.refs;
      this.labels.clear();
      this.scope.replaceChildren(new Option("HEAD", "HEAD"), new Option("All Commits", "ALL"));
      for (const [kind, title] of [["local", "Branches"], ["remote", "Remote-tracking"], ["tag", "Tags"]]) {
        const group = document.createElement("optgroup");
        group.label = title;
        for (const ref of h.refs) {
          if (ref.kind !== kind) continue;
          const prefix = kind === "remote" ? "remote: " : "";
          const option = new Option(prefix + refLabel(ref) + (ref.tip ? "" : " (no commit)"), ref.name);
          option.title = refDescription(ref);
          option.disabled = !ref.tip;
          group.append(option);
          if (ref.tip) {
            const list = this.labels.get(ref.tip) || [];
            list.push(ref);
            this.labels.set(ref.tip, list);
          }
        }
        if (group.children.length) this.scope.append(group);
      }
      if (![...this.scope.options].some(option => option.value === h.scope)) {
        this.scope.add(new Option(h.scope, h.scope));
      }
      this.visible.clear();
      this.space.replaceChildren();
    }
    this.scope.value = h.scope;
    this.scope.title = h.scope;
    this.scope.disabled = !h.repo?.available;
    this.refPicker.refresh();
  }

  private render(scrollTop?: number) {
    const h = this.history;
    this.refreshRefs();
    this.columns.refresh();
    for (const tab of ui("repos").querySelectorAll<HTMLButtonElement>("button[data-repo]")) {
      tab.setAttribute("aria-current", String(tab.dataset.repo === String(h.repo?.id)));
    }
    const branch = h.branch ?? (h.head ? "Detached" : "No commit");
    describe(ui("checkout"), h.snapshot ? "Checkout · " + branch + (h.head ? " @ " + h.head.slice(0, 8) : "") : "Checkout · Unverified");
    ui("boundary").hidden = !h.shallow;
    if (h.rows !== this.matchedRows || this.query !== this.matchedQuery) {
      this.matchedRows = h.rows;
      this.matchedQuery = this.query;
      this.matches.clear();
      if (this.query) {
        h.rows.forEach((_, i) => { if (h.matches(i, this.query)) this.matches.add(i); });
      }
    }
    ui("counts").textContent = this.query ? this.matches.size + " in " + h.rows.length + " loaded" : "";
    this.search.disabled = !h.rows.length;
    ui<HTMLButtonElement>("more").disabled = !this.query || h.busy;
    ui<HTMLButtonElement>("oldest").disabled = !h.rows.length || h.busy;
    ui<HTMLButtonElement>("newest").disabled = !h.rows.length || h.busy;
    ui<HTMLButtonElement>("back").disabled = !h.canReturn || h.busy;
    ui("cancel").hidden = !h.busy;
    ui("empty").hidden = !!h.rows.length;
    ui("empty").textContent = h.busy ? "Reading local history…" :
      h.error ? "History unavailable" : h.snapshot ? "No commits in this history" : "No history loaded";
    this.grid.setAttribute("aria-busy", String(h.busy));
    this.grid.setAttribute("aria-rowcount", h.total === null ? "-1" : String(h.total + 1));
    const range = h.rows.length ? (h.offset + 1).toLocaleString() + "–" + (h.offset + h.rows.length).toLocaleString() : "0";
    ui("range").textContent = "Rows " + range + (h.total !== null ? " of " + h.total.toLocaleString() : "");
    describe(ui("progress"), h.message || (h.busy ? "Reading…" : this.query ? "Find Next searches forward" : ""));
    ui("selection").textContent = h.selected.size + " selected";
    showFailure(h.error || this.auxiliaryError || this.saveError || this.columnError);
    this.space.style.height = h.rows.length * this.height + "px";
    if (scrollTop !== undefined) {
      // Clamp against the new rows, before stale virtual nodes are removed.
      // A short final page stays in view at the bottom after a prepend.
      const lastTop = Math.max(0, h.rows.length * this.height - this.scroll.clientHeight);
      this.scroll.scrollTop = Math.min(scrollTop, lastTop);
      this.lastScroll = this.scroll.scrollTop;
    }
    this.paint();
    this.detail(h.rows[h.active]);
    this.quickLook?.refresh();
    this.revision.refresh();
    this.palette?.refresh();
    (this.selectedFiles ?? this.ordinarySelected)?.refresh();
    this.following?.refresh();
    this.singleFollow?.refresh();
    this.links?.refresh();
    this.signals.refresh();
    this.updateChanges();
    if (this.workspace && !h.busy) this.record();
  }

  // Only the visible rows and a small margin need SVG nodes. Reuse a row only
  // while its absolute slot and SHA are both unchanged in the same snapshot.
  private paint() {
    const h = this.history;
    const first = Math.max(0, Math.floor(this.scroll.scrollTop / this.height) - 5);
    const end = Math.min(h.rows.length, Math.ceil((this.scroll.scrollTop + this.scroll.clientHeight) / this.height) + 5);
    for (const [absolute, item] of this.visible) {
      const i = absolute - h.offset;
      if (i < first || i >= end || item.dataset.sha !== h.rows[i]?.sha) {
        item.remove();
        this.visible.delete(absolute);
      }
    }
    let activeId: string | undefined;
    let previous: HTMLElement | undefined;
    for (let i = first; i < end; i++) {
      const slot = h.offset + i;
      let item = this.visible.get(slot);
      if (!item) {
        item = this.createRow(h.rows[i], h.graph[i], slot);
        this.visible.set(slot, item);
        if (previous) previous.after(item);
        else this.space.prepend(item);
      }
      previous = item;
      item.style.top = i * this.height + "px";
      item.setAttribute("aria-selected", String(h.selected.has(h.rows[i].sha)));
      item.classList.toggle("active", i === h.active);
      item.classList.toggle("match", this.matches.has(i));
      if (i === h.active) activeId = item.id;
    }
    if (!activeId) this.grid.removeAttribute("aria-activedescendant");
    else if (this.grid.getAttribute("aria-activedescendant") !== activeId) {
      this.grid.setAttribute("aria-activedescendant", activeId);
    }
  }

  private createRow(commit: Commit, graph: GraphRow, index: number): HTMLElement {
    const item = document.createElement("div");
    item.className = "commit";
    item.id = "row-" + index;
    item.dataset.index = String(index);
    item.dataset.sha = commit.sha;
    item.setAttribute("role", "row");
    item.setAttribute("aria-rowindex", String(index + 2));
    this.columns.cells(item, commit, graph);
    this.signals.decorate(item, commit);
    return item;
  }

  private detail(row?: Commit) {
    const refs = row ? this.labels.get(row.sha) || [] : [];
    describe(ui("subject"), row ? row.subject || "(no subject)" : "Commit details");
    ui("sha").textContent = row?.sha ?? "";
    ui("parents").textContent = row ? row.parents.join("\n") || "None" : "";
    ui("author").textContent = row ? row.author + " · " + row.authored_at : "";
    ui("committer").textContent = row ? row.committer + " · " + row.committed_at : "";
    ui("refs-label").hidden = ui("refs").hidden = !refs.length;
    ui("refs").textContent = refs.map(refDescription).join("\n");
  }
}
