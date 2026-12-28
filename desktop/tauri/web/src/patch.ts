// Identifiers in Details are for comparison only. Native code resolves the
// actual page, checkout and parent from opaque tickets and an ordinal.
type PatchFormat = "raw" | "email";
type PatchRequest =
  | { kind: "preview"; ticket: string; format: PatchFormat; parent: number | null }
  | { kind: "save"; ticket: string }
  | { kind: "cancel" };
interface PatchReady {
  kind: "ready";
  ticket: string;
  commit: string;
  parent: string | null;
  format: PatchFormat;
  size: number;
  sha256: string;
  preview: string | null;
  truncated: boolean;
}
type PatchReply =
  | { kind: "preview"; value: PatchReady | { kind: "parents" } }
  | { kind: "saved"; value: { size: number; sha256: string } }
  | { kind: "cancelled" };

function patchMatches(details: RevisionDetails, format: PatchFormat, ordinal: number | null,
                      ready: PatchReady): boolean {
  const merge = details.parents.length > 1;
  if (merge && (format !== "raw" || !ordinal || !Number.isInteger(ordinal) || !details.parents[ordinal - 1])) return false;
  if (!merge && ordinal !== null) return false;
  const expected = details.parents[(ordinal ?? 1) - 1] ?? null;
  return ready.commit === details.sha && ready.parent === expected && ready.format === format &&
    Number.isInteger(ready.size) && ready.size > 0 && ready.size <= 1024 * 1024 &&
    /^[0-9a-f]{64}$/.test(ready.sha256) && !!ready.ticket;
}

class PatchDialog {
  private readonly dialog = revisionNode("dialog", "", "patch-view");
  private readonly status = revisionNode("div", "", "patch-status");
  private readonly error = revisionNode("div", "", "patch-error");
  private readonly text = revisionNode("pre", "", "patch-text");
  private readonly controls = revisionNode("footer");
  private readonly back = revisionButton("Back to Details", () => this.close(), "patch-back");
  private readonly save = revisionNode("button", "Save As…", "patch-save");
  private ready?: PatchReady;
  pending = Promise.resolve();

  constructor(private readonly ticket: string, private readonly details: RevisionDetails,
              private readonly current: () => boolean) {
    const title = revisionNode("strong", "Create patch · " + details.sha, "patch-title");
    this.dialog.setAttribute("aria-labelledby", title.id);
    this.status.setAttribute("role", "status");
    this.error.setAttribute("role", "alert");
    this.text.tabIndex = 0;
    this.save.type = "button";
    this.save.hidden = true;
    this.save.onclick = event => {
      if (event.isTrusted && this.ready) this.pending = this.choose(this.ready);
    };
    this.dialog.oncancel = event => {
      event.preventDefault();
      this.close();
    };
    this.dialog.append(title, this.status, this.error, this.text, this.controls);
    const merge = details.parents.length > 1;
    if (merge) {
      this.status.textContent = "Choose a parent for the raw comparison. Email patches do not support merges.";
      details.parents.forEach((sha, i) => {
        const parent = revisionButton("Parent " + (i + 1), () => this.prepare("raw", i + 1));
        parent.title = sha;
        parent.setAttribute("aria-label", parent.textContent + " · " + sha);
        this.controls.append(parent);
      });
    } else {
      this.status.textContent = "Raw contains committed changes. Email also includes the author and message. Neither sends mail.";
      this.controls.append(
        revisionButton("Raw Patch", () => this.prepare("raw", null), "patch-raw"),
        revisionButton("Email Patch", () => this.prepare("email", null), "patch-email"));
    }
    this.controls.append(this.save, this.back);
    document.body.append(this.dialog);
    this.dialog.showModal();
  }

  get open() { return this.dialog.open; }

  close() {
    if (!this.open) return;
    this.ready = undefined;
    this.dialog.close();
    this.dialog.remove();
    void window.sg.patch({kind: "cancel"}).catch(() => {});
  }

  private busy(active: boolean) {
    for (const button of this.controls.querySelectorAll("button")) {
      if (button !== this.back) button.disabled = active;
    }
    this.save.hidden = !this.ready;
  }

  private prepare(format: PatchFormat, parent: number | null) {
    this.pending = this.preview(format, parent);
  }

  private async preview(format: PatchFormat, parent: number | null) {
    this.error.textContent = this.text.textContent = "";
    this.ready = undefined;
    this.busy(true);
    this.status.textContent = "Verifying committed objects…";
    try {
      if (!this.current()) throw Error();
      const reply = await window.sg.patch({kind: "preview", ticket: this.ticket, format, parent});
      if (!this.open || !this.current() || reply.kind !== "preview" || reply.value.kind !== "ready" ||
          !patchMatches(this.details, format, parent, reply.value)) throw Error();
      const file = this.ready = reply.value;
      const preview = file.truncated ? "Showing the first 128 KiB. " : file.preview === null ? "No UTF-8 preview. " : "";
      this.status.textContent = (format === "raw" ? "Raw" : "Email") + " · From " +
        (file.parent ?? "empty tree") + " · " + file.size + " bytes · SHA-256 " + file.sha256 +
        ". " + preview + "Save within two minutes to a new .patch file outside repositories.";
      this.text.textContent = file.preview ?? "";
      this.text.scrollTop = this.text.scrollLeft = 0;
    } catch (error) {
      this.status.textContent = "";
      this.error.textContent = typeof error === "string" ? error : "The selection changed. Reopen Details.";
    } finally {
      if (this.open) this.busy(false);
    }
  }

  private async choose(file: PatchReady) {
    this.ready = undefined;
    this.busy(true);
    this.status.textContent = "Choose a new file in a private local folder. The committed patch will be checked again.";
    try {
      if (!this.current()) throw Error();
      const reply = await window.sg.patch({kind: "save", ticket: file.ticket});
      if (!this.open) return;
      if (reply.kind === "cancelled") {
        this.status.textContent = "Save cancelled. Choose a format or parent for a fresh preview.";
      } else if (reply.kind === "saved" && reply.value.sha256 === file.sha256 && reply.value.size === file.size) {
        this.status.textContent = "Saved " + file.size + " bytes · SHA-256 " + file.sha256;
      } else throw Error();
    } catch (error) {
      this.status.textContent = "";
      this.error.textContent = typeof error === "string" ? error : "Save unconfirmed. Check the destination before retrying.";
    } finally {
      if (this.open) this.busy(false);
    }
  }
}
