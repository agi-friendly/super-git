type Choice = "main" | "linked";
type WarningRecord = { name: string; locked: boolean };
type Commit = { sha: string; parents: string[]; subject: string };
interface View {
  choice: Choice;
  generation: number;
  branch: string;
  head: string;
  warnings: WarningRecord[];
  offset: number;
  total: number;
  next: number | null;
  commits: Commit[];
}

interface Window {
  __TAURI_INTERNALS__: {
    invoke(command: "start"): Promise<{ check: boolean }>;
    invoke(command: "choose_folder", data: { generation: number }): Promise<View>;
    invoke(command: "next_page", data: { generation: number; offset: number }): Promise<View>;
    invoke(command: "clear_example", data: { generation: number }): Promise<void>;
    invoke(command: "report", data: { ok: boolean }): Promise<void>;
  };
}

// Native owns the grant and page seam. Never display a mismatched
// checkout, a truncated page or a path in place of a record name.
function matchesPage(page: View, generation: number, prior?: View): boolean {
  const offset = prior ? prior.next : 0;
  if ((page.choice !== "main" && page.choice !== "linked") || page.generation !== generation ||
      page.branch !== (page.choice === "main" ? "main" : "topic") || offset === null || page.offset !== offset ||
      !Number.isSafeInteger(page.total) || page.total <= offset ||
      !Array.isArray(page.commits) || page.commits.length !== Math.min(100, page.total - offset) ||
      page.next !== (offset + 100 < page.total ? offset + 100 : null) ||
      !Array.isArray(page.warnings) || !page.warnings.every((entry, i) =>
        typeof entry.name === "string" && /^[A-Za-z0-9_-]{1,64}$/.test(entry.name) &&
        typeof entry.locked === "boolean" && (!i || page.warnings[i - 1].name < entry.name))) return false;

  if (prior && (prior.choice !== page.choice || prior.generation !== generation || page.head !== prior.head ||
      page.total !== prior.total || page.warnings.length !== prior.warnings.length ||
      page.warnings.some((item, i) => item.name !== prior.warnings[i].name || item.locked !== prior.warnings[i].locked))) {
    return false;
  }
  const oid = (sha: string) => typeof sha === "string" && /^(?:[a-f0-9]{40}|[a-f0-9]{64})$/.test(sha) &&
    sha.length === page.head.length && !/^0+$/.test(sha);
  const seen = new Set(prior?.commits.map(commit => commit.sha));
  return oid(page.head) && (prior || page.commits[0].sha === page.head) && page.commits.every(commit => {
    if (!oid(commit.sha) || seen.has(commit.sha) || (prior && commit.sha === page.head) ||
        !Array.isArray(commit.parents) || !commit.parents.every(oid) || typeof commit.subject !== "string") return false;
    seen.add(commit.sha);
    return true;
  });
}

class ExampleReader {
  private generation = 0;
  pending: "choose" | "next" | "clear" | null = null;
  page?: View;
  status = "No checkout selected.";
  state = "idle";

  constructor(private readonly native: Window["__TAURI_INTERNALS__"], private readonly render: () => void) {}

  async read(action: "choose" | "next") {
    const prior = action === "next" ? this.page : undefined;
    if (this.pending || (action === "next" && prior?.next == null)) return;
    // A new picker always retires the old selection. Only the native
    // result can identify the checkout, even if the folder has returned.
    const generation = prior ? this.generation : ++this.generation;
    if (!prior) this.page = undefined;
    this.pending = action;
    this.status = prior ? "Checking the next page…" : "Waiting for folder selection and review in macOS…";
    this.state = "busy";
    this.render();
    try {
      const page = prior ? await this.native.invoke("next_page", { generation, offset: prior.next! }) :
        await this.native.invoke("choose_folder", { generation });
      if (generation !== this.generation) return;
      if (!matchesPage(page, generation, prior)) throw Error();
      this.page = page;
      this.state = "ready";
      this.status = (page.choice === "main" ? "Main" : "Linked") + " · " + page.total + " commits at HEAD";
    } catch (error) {
      if (generation !== this.generation) return;
      this.page = undefined;
      this.state = error === "cancelled" ? "cancelled" : "error";
      this.status = error === "cancelled" ? "Cancelled. No checkout selected." :
        error === "busy" ? "Reader busy. Choose an example again shortly." :
        "History unavailable. Choose again or start a fresh Practice session.";
    } finally {
      if (generation === this.generation) {
        this.pending = null;
        this.render();
      }
    }
  }

  async clear() {
    if (this.pending === "clear" || (!this.page && !this.pending)) return;
    // Retire the display immediately. The worker can finish before the
    // native owner receives cancellation or after a new choice is made.
    const generation = ++this.generation;
    this.page = undefined;
    this.pending = "clear";
    this.state = "busy";
    this.status = "Clearing the selection…";
    this.render();
    try {
      await this.native.invoke("clear_example", { generation });
      this.state = "idle";
      this.status = "Selection cleared. Choose one example to inspect.";
    } catch {
      this.state = "error";
      this.status = "Could not confirm cancellation. Reopen Practice.";
    } finally {
      this.pending = null;
      this.render();
    }
  }
}
