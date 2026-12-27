import AppKit

// Everything in this controller is local review metadata. It never receives
// the editor's draft or a command that could move a Git reference.
@MainActor
final class CheckpointController: NSObject {
    private let ui: HistoryWindow
    private let offscreen: Bool
    private var store = CheckpointStore()
    private var loadFailure = false
    private var request: RefQuery?
    private var location: Location?
    private var generation = 0
    private var hasMore = false
    private var filtered = false
    private var opening = false
    private(set) var saving = false
    private struct PageJump {
        let start: Int
        let origin: Set<LogEntry.RowKey>
        let cued: Bool
    }
    private var pageJump: PageJump?
    private var presented: CheckResult?
    private var ids = Set<String>()
    private(set) var state = "unset"
    private(set) var saved: SavedCheck?
    private(set) var pending = false
    private(set) var sheet: CheckpointSheet?
    private(set) var visible = [Int]()
    private(set) var prior = [Int]()
    private(set) var reason = ""
    var active: Bool { opening || sheet != nil }
    var count: Int { ids.count }
    var interactive = false { didSet { controls() } }
    var update: () -> Void = {}
    var catalogState: () -> RepoManagerState? = { nil }
    var settled: () -> Void = {}
    var more: () -> Void = {}
    private var bar: CheckpointBar { ui.history.checks }

    init(ui: HistoryWindow, offscreen: Bool) {
        self.ui = ui
        self.offscreen = offscreen
        super.init()
        for (button, action) in [(bar.review, #selector(review)), (bar.cued, #selector(toggleCues)),
                                 (bar.next, #selector(forward)), (bar.previous, #selector(backward))] {
            button.target = self
            button.action = action
        }
        ui.history.cues.onUpdate = { [weak self] in
            self?.refreshVisibility()
            DispatchQueue.main.async { [weak self] in self?.finishPageJump() }
        }
        reset()
    }

    func load() {
        do { store = try CheckpointStore.load() }
        catch { loadFailure = true }
    }

    func reset() {
        generation += 1
        opening = false
        pending = false
        pageJump = nil
        request = nil
        location = nil
        saved = nil
        state = "unset"
        ids = []
        reason = ""
        bar.cued.state = .off
        refreshVisibility()
    }

    func display(page: Page, scope: RefScope, combined: Bool, filtered: Bool, hasMore: Bool) {
        self.hasMore = hasMore
        self.filtered = filtered
        if filtered { pageJump = nil }
        if combined {
            reset()
            state = "combined"
            refreshVisibility()
            return
        }
        let query = RefQuery(page: page, scope: scope)
        if let request, CheckIdentity(query) == CheckIdentity(request),
           request.checkout.memberId == query.checkout.memberId,
           request.scope.snapshot == scope.snapshot && request.head == query.head {
            refreshVisibility()
            return
        }
        reset()
        request = query
        location = page.location
        if loadFailure {
            state = "error"
            reason = "Local checkpoint data is unreadable. The file has been preserved."
        } else {
            saved = store.saved(for: query)
            if saved != nil { compare(query, reviewing: false) }
            else if scope.kind == "head" && page.head == nil { state = "empty" }
        }
        refreshVisibility()
    }

    func unavailable(combined: Bool) {
        // Do not reopen a failed or mixed view as a valid HEAD review.
        // Only a successfully rendered scope can create a new checkpoint.
        reset()
        state = combined ? "combined" : "unverified"
        reason = "History unavailable. Reload before checking it."
        refreshVisibility()
    }

    private func compare(_ query: RefQuery, reviewing: Bool) {
        generation += 1
        let ticket = generation
        let baseline = saved
        pending = true
        opening = reviewing
        refreshVisibility()
        if reviewing { update() }
        let catalog = catalogState()
        DispatchQueue.global(qos: .userInitiated).async {
            let comparison = Result { try CheckResult.compare(query, with: baseline, in: catalog) }
            DispatchQueue.main.async {
                guard ticket == self.generation else { return }
                self.pending = false
                self.opening = false
                let result: CheckResult
                switch comparison {
                case .success(let checked): result = checked
                case .failure(let error): result = .unavailable(error.localizedDescription)
                }
                self.apply(result)
                if reviewing {
                    self.present(result)
                    self.settled()
                }
            }
        }
    }

    private func apply(_ result: CheckResult) {
        state = result.state
        reason = result.reason ?? ""
        ids = Set(result.newIds)
        refreshVisibility()
    }

    private var matches: [Int] {
        if bar.cued.state != .on { return visible }
        let marked = Set(ui.history.cues.marked)
        return visible.filter { marked.contains($0) }
    }

    private func refreshVisibility() {
        let history = ui.history
        let verified = !pending && (state == "current" || state == "new")
        let tips = verified ? Set(saved?.checkpoint.roots.map(\.tip) ?? []) : []
        visible = verified ? history.entries.indices.filter { ids.contains(history.entries[$0].commit.sha) } : []
        prior = verified ? history.entries.indices.filter { tips.contains(history.entries[$0].commit.sha) } : []
        bar.apply(new: visible, prior: prior, verified: verified)
        if !history.cues.enabled { bar.cued.state = .off }
        bar.cued.isHidden = !history.cues.enabled || !verified
        let summary: String
        if pending { summary = "Comparing local history…" }
        else {
            switch state {
            case "new":
                var parts = ["\(ids.count) new"]
                if visible.count != ids.count { parts.append("\(visible.count) shown") }
                if history.cues.enabled {
                    let cues = Set(history.cues.marked)
                    parts.append("\(visible.filter { cues.contains($0) }.count) with cues")
                }
                summary = parts.joined(separator: "   ·   ")
            case "current": summary = "No new commits"
            case "combined": summary = "Checkpoints are separate for each worktree. Open a single log."
            case "empty": summary = "No commits to check"
            case "unverified": summary = "Unverified   ·   " + reason
            case "error": summary = reason
            default: summary = request == nil ? "Choose a log" : "No checkpoint for this checkout and scope"
            }
        }
        let date = saved.map { value in
            let stamp = value.date.formatted(date: .abbreviated, time: .shortened)
            return (value.example ? "Example" : "Checked") + "  " + stamp
        }
        bar.status.stringValue = verified ? [summary, date].compactMap { $0 }.joined(separator: "   ·   ") : summary
        bar.status.toolTip = bar.status.stringValue
        bar.status.textColor = ["unverified", "error"].contains(state) ? .systemOrange : .labelColor
        controls()
    }

    private func controls() {
        let available = interactive && !active && !pending && !loadFailure && request != nil
        bar.review.isEnabled = available && state != "empty"
        bar.review.title = saved == nil ? "Set Checkpoint…" : "Checkpoint…"
        bar.cued.isEnabled = available
        let canJump = available && state == "new" &&
            (bar.cued.state == .off || ui.history.cues.pending == 0)
        bar.previous.isEnabled = canJump && !matches.isEmpty
        bar.next.isEnabled = canJump && (!matches.isEmpty || canLoadNew)
    }

    private var canLoadNew: Bool { hasMore && !filtered && visible.count < ids.count }

    @objc private func toggleCues() {
        pageJump = nil
        refreshVisibility()
    }
    @objc private func forward() { jump(1) }
    @objc private func backward() { jump(-1) }

    private func jump(_ direction: Int) {
        guard direction > 0 ? bar.next.isEnabled : bar.previous.isEnabled else { return }
        let row = ui.history.table.selectedRow
        if direction > 0 {
            if let next = matches.first(where: { $0 > row }) { select(next) }
            else if canLoadNew {
                // Continue one page at a time. Reuse the existing anchor
                // checks rather than issuing an unbounded automatic walk.
                let origin = Set(ui.history.selection.map(\.rowKey))
                pageJump = PageJump(start: ui.history.entries.count, origin: origin, cued: bar.cued.state == .on)
                more()
            } else if let first = matches.first { select(first) }
        } else if let prior = matches.last(where: { $0 < row }) ?? matches.last {
            select(prior)
        }
    }

    func finishPageJump() {
        guard interactive, let jump = pageJump else { return }
        if jump.cued && ui.history.cues.pending > 0 { return }
        pageJump = nil
        let current = Set(ui.history.selection.map(\.rowKey))
        // A background path lookup must not steal a later manual selection.
        guard current == jump.origin, !filtered, jump.cued == (bar.cued.state == .on) else { return }
        if let row = matches.first(where: { $0 >= jump.start }) { select(row) }
        else if canLoadNew { bar.status.stringValue = "No match on this page. Use Next New to continue." }
        else if let first = matches.first { select(first) }
    }

    private func select(_ row: Int) {
        let table = ui.history.table
        table.selectRowIndexes(IndexSet(integer: row), byExtendingSelection: false)
        table.scrollRowToVisible(row)
        table.window?.makeFirstResponder(table)
    }

    @objc private func review() {
        guard let request, bar.review.isEnabled else { return }
        pageJump = nil
        compare(request, reviewing: true)
    }

    private func present(_ result: CheckResult) {
        guard let request, let page = location else {
            update()
            return
        }
        let sheet = CheckpointSheet(location: page, scope: request.scope, result: result, saved: saved)
        for (button, action) in [(sheet.cancel, #selector(cancel)), (sheet.confirm, #selector(confirm)),
                                 (sheet.forget, #selector(forget))] {
            button.target = self
            button.action = action
        }
        self.sheet = sheet
        presented = result
        update()
        if !offscreen { ui.window.beginSheet(sheet.window) }
        sheet.window.contentView?.layoutSubtreeIfNeeded()
    }

    @objc private func confirm() {
        guard let sheet, !saving, sheet.confirm.isEnabled, sheet.acknowledge.state == .on,
              let request, let presented, let reviewed = presented.current else { return }
        saving = true
        sheet.setBusy(true)
        let baseline = saved
        var query = request
        query.scope.snapshot = presented.snapshot
        let checked = query
        let catalog = catalogState()
        DispatchQueue.global(qos: .userInitiated).async {
            let result = Result { try CheckResult.compare(checked, with: baseline, in: catalog) }
            DispatchQueue.main.async {
                self.saving = false
                do {
                    let fresh = try result.get()
                    guard fresh.current?.witness == reviewed.witness, fresh.current?.key == reviewed.key,
                          fresh.state == presented.state else {
                        throw ReaderError(message: "The reviewed tips changed.")
                    }
                    try self.store.save(reviewed, for: request)
                    self.saved = self.store.saved(for: request)
                    self.apply(CheckResult(snapshot: fresh.snapshot, current: reviewed, state: "current", reason: nil, newIds: []))
                    self.close()
                } catch {
                    self.apply(.unavailable("Checkpoint not saved. Reload the log."))
                    sheet.setBusy(false)
                    sheet.message("Checkpoint not saved. " + error.localizedDescription + " Cancel and reload.")
                    sheet.acknowledge.isEnabled = false
                    self.settled()
                }
            }
        }
    }

    @objc private func forget() {
        guard let sheet, !saving, sheet.forget.isEnabled, sheet.acknowledge.state == .on,
              let request, saved != nil else { return }
        do {
            try store.save(nil, for: request)
            saved = nil
            state = "unset"
            reason = ""
            ids = []
            refreshVisibility()
            close()
        } catch {
            sheet.message(error.localizedDescription)
            settled()
        }
    }

    @objc private func cancel() {
        if !saving { close() }
    }

    private func close() {
        if let sheet, !offscreen { ui.window.endSheet(sheet.window) }
        sheet = nil
        presented = nil
        update()
        settled()
    }
}
