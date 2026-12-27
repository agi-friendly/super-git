import AppKit

@MainActor
final class FetchController: NSObject {
    private let offscreen: Bool
    private weak var panel: OverviewPanel?
    private var catalog: RepoManagerState?
    private(set) var sheet: FetchSheet?
    private(set) var detail: CommitDetailSheet?
    private(set) var rows = [FetchRow]()
    private(set) var mode = "review"
    private var selected = 0
    private var stopRequested = false
    private var journal = FetchJournal()
    #if UI_TESTS
    var loseNextResponse = false
    #endif
    // Keep credentials out of rows, logs, journals and reusable plans.
    // The generated demo account is available only on the local test path.
    var demoAccount: FetchCredential?
    private(set) var auth: CredentialSheet?
    private(set) var authDestination = ""
    private var attached = [String: FetchCredential]()
    private var busy = false
    var running: Bool { mode == "running" }
    var active: Bool { sheet != nil || busy }
    var settled: () -> Void = {}
    var refresh: () -> Void = {}

    init(offscreen: Bool) {
        self.offscreen = offscreen
    }

    func review(_ panel: OverviewPanel, catalog: RepoManagerState?) {
        guard !active, panel.fetch.isEnabled else { return }
        self.panel = panel
        self.catalog = catalog
        busy = true
        panel.reading = true
        panel.message("Reviewing destinations and upstreams for Open Tabs offline…")
        let input = panel.rows
        DispatchQueue.global(qos: .userInitiated).async {
            let result = Result { () -> (FetchJournal, [FetchRow]) in
                let journal = try FetchJournal.load()
                return (journal, FetchRow.prepare(input, journal: journal, catalog: catalog))
            }
            DispatchQueue.main.async {
                self.busy = false
                panel.reading = false
                do {
                    (self.journal, self.rows) = try result.get()
                    self.present(panel)
                } catch {
                    panel.message("Cannot read the local fetch record. Fetch is disabled.", warning: true)
                }
                self.settled()
            }
        }
    }

    private func present(_ panel: OverviewPanel) {
        let sheet = FetchSheet()
        self.sheet = sheet
        selected = 0
        mode = "review"
        stopRequested = false
        sheet.onSelect = { [weak self] index in self?.selected = index }
        sheet.onToggle = { [weak self] index in
            guard let self, self.mode == "review", self.rows.indices.contains(index),
                  self.rows[index].preview != nil,
                  self.rows[index].canToggle(approved: FetchRow.approvedCheckouts(self.rows)) else { return }
            self.rows[index].checked.toggle()
            if !self.rows[index].checked { self.forget(index) }
            self.selected = index
            self.display()
        }
        for (button, action) in [(sheet.close, #selector(close)), (sheet.execute, #selector(execute)),
                                 (sheet.retry, #selector(retry)), (sheet.stop, #selector(stop)),
                                 (sheet.inspect, #selector(inspect)), (sheet.credential, #selector(requestCredential)),
                                 (sheet.removeCredential, #selector(removeCredential))] {
            button.target = self
            button.action = action
        }
        sheet.changes.target = self
        sheet.changes.doubleAction = #selector(doubleClick)
        display()
        if !offscreen { panel.window.beginSheet(sheet.window) }
        sheet.window.contentView?.layoutSubtreeIfNeeded()
    }

    private func display() {
        let approved = rows.filter(\.checked)
        let summary: String
        let note: String
        switch mode {
        case "review":
            let count = Set(approved.flatMap(\.targets).map(\.key)).count
            let limit = rows.reduce(0) { $0 + $1.checkouts.count } > FetchRow.checkoutLimit
                ? "   ·   \(FetchRow.approvedCheckouts(rows)) of \(FetchRow.checkoutLimit) worktrees allowed" : ""
            summary = "\(approved.count) of \(rows.count) groups selected   ·   \(count) tracking refs" + limit
            let scope = "Open Tabs upstreams only. Log selections and filters have no effect."
            if !rows.contains(where: { $0.preview != nil }) {
                note = scope + " No eligible groups. Select a blocked row to see why."
            } else if approved.isEmpty {
                note = scope + " Check a group, then choose Fetch Selected."
            } else {
                note = rows.contains(where: \.isHTTPS)
                    ? "Review each URL and authentication choice. Only checked groups will be fetched."
                    : "Only checked groups will be fetched. Hover over the repository for its local source path."
            }
        case "running":
            summary = "Each repository has its own result."
            note = stopRequested ? "Stopping after this group. Completed updates will remain." :
                                   "Fetching only the reviewed refs. You can stop before the next group."
        default:
            let success = approved.filter { $0.status == "Updated" || $0.status == "Unchanged" }.count
            let uncertain = approved.contains { $0.status == "Unconfirmed" }
            let headline = success == approved.count ? "Complete" : (success > 0 ? "Partial success" : "Not completed")
            summary = "\(headline)   ·   \(success) of \(approved.count) confirmed"
            note = uncertain ? "A result is unconfirmed. Check local refs before deciding whether to fetch again." :
                "New commits are counted from each previous tracking tip. Completed updates stay in place."
        }
        sheet?.display(rows, selecting: selected, mode: mode, summary: summary, note: note)
    }

    @objc private func requestCredential() {
        guard let sheet, mode == "review", auth == nil, rows.indices.contains(selected),
              let plan = rows[selected].preview, rows[selected].isHTTPS, !rows[selected].hasCredential else { return }
        // Even a misconfigured test launcher must never invite real input
        // for an endpoint using the disposable trust root.
        guard !plan.demo || demoAccount != nil else {
            sheet.note.stringValue = "Use the dedicated HTTPS demo launcher."
            settled()
            return
        }
        let dialog = CredentialSheet(destination: plan.source, demo: plan.demo)
        authDestination = plan.source
        auth = dialog
        for (button, action) in [(dialog.cancel, #selector(cancelCredential)),
                                 (dialog.accept, #selector(acceptCredential)),
                                 (dialog.useDemo, #selector(acceptDemo))] {
            button.target = self
            button.action = action
        }
        if !offscreen { sheet.window.beginSheet(dialog.window) }
        dialog.window.contentView?.layoutSubtreeIfNeeded()
        settled()
    }

    @objc private func cancelCredential() { finishCredential(nil) }

    @objc private func acceptCredential() {
        guard let auth, auth.validate(), rows[selected].preview?.demo == false else { return }
        finishCredential(FetchCredential(username: auth.username.stringValue, token: auth.token.stringValue))
    }

    @objc private func acceptDemo() {
        guard let demoAccount, rows[selected].preview?.demo == true else { return }
        finishCredential(demoAccount)
    }

    private func finishCredential(_ value: FetchCredential?) {
        guard let auth, let sheet else { return }
        if let value, let plan = rows[selected].preview, plan.source == authDestination {
            attached[plan.planId] = value
            rows[selected].hasCredential = true
        }
        auth.clear()
        if !offscreen { sheet.window.endSheet(auth.window) }
        self.auth = nil
        authDestination = ""
        display()
        settled()
    }

    private func forget(_ index: Int) {
        guard let plan = rows[index].preview else { return }
        attached.removeValue(forKey: plan.planId)
        rows[index].hasCredential = false
    }

    private func discardCredentials() {
        attached.removeAll()
        for index in rows.indices { rows[index].hasCredential = false }
    }

    @objc private func removeCredential() {
        guard mode == "review", auth == nil, rows.indices.contains(selected) else { return }
        forget(selected)
        display()
        settled()
    }

    @objc private func execute() {
        guard mode == "review", auth == nil, !busy, sheet?.execute.isEnabled == true,
              (1...FetchRow.checkoutLimit).contains(FetchRow.approvedCheckouts(rows)) else { return }
        mode = "running"
        for index in rows.indices where rows[index].status == "Ready" {
            if !rows[index].checked { forget(index) }
            rows[index].status = rows[index].checked ? "Queued" : "Skipped"
            rows[index].time = ""
            rows[index].detail = rows[index].checked ? "Waiting for the previous group." : "Not selected."
        }
        runNext()
    }

    @objc private func stop() {
        guard running else { return }
        stopRequested = true
        sheet?.stop.isEnabled = false
        display()
    }

    private func runNext() {
        if stopRequested {
            for index in rows.indices where rows[index].status == "Queued" {
                rows[index].status = "Stopped"
                rows[index].detail = "Stopped before this group began."
            }
        }
        guard let index = rows.firstIndex(where: { $0.status == "Queued" }),
              let plan = rows[index].preview else {
            discardCredentials()
            mode = "results"
            selected = rows.firstIndex { !$0.changes.isEmpty } ?? rows.firstIndex(where: \.checked) ?? 0
            display()
            settled()
            return
        }
        selected = index
        let row = rows[index]
        let targets = row.targets
        let catalog = self.catalog
        let start = Date()
        do {
            try journal.record(targets, originId: plan.originId, state: "Unconfirmed", at: start)
        } catch {
            rows[index].status = "Failed"
            rows[index].time = FetchJournal.stamp(start)
            rows[index].detail = "Cannot save local intent. Nothing was started."
            stopRequested = true
            runNext()
            return
        }
        let credential = attached.removeValue(forKey: plan.planId)
        rows[index].hasCredential = false
        rows[index].status = "Fetching"
        rows[index].time = FetchJournal.stamp(start)
        rows[index].detail = "Receiving and checking Git objects…"
        display()
        DispatchQueue.global(qos: .userInitiated).async {
            let result = Result {
                do { try row.verifyScope(in: catalog) }
                catch {
                    // No request or credentials have left the app. Only this
                    // preflight failure is known to precede the execution.
                    throw ReaderError(message: "Cannot verify the reviewed worktrees. Refresh Overview and review again.",
                                      outcome: "failed")
                }
                return try plan.execute(targets, credential: credential)
            }
            DispatchQueue.main.async {
                #if UI_TESTS
                if self.loseNextResponse {
                    self.loseNextResponse = false
                    self.record(index, plan, .failure(ReaderError(message: "Simulated missing response.")))
                    return
                }
                #endif
                self.record(index, plan, result)
            }
        }
    }

    private func record(_ index: Int, _ plan: FetchReport, _ result: Result<FetchReport, Error>) {
        let end = Date()
        rows[index].time = FetchJournal.stamp(end)
        switch result {
        case .success(let report):
            rows[index].apply(report)
        case .failure(let error):
            // A disconnected helper may have published its refs. Only a
            // structured pre-publication refusal counts as a known failure.
            if let failure = error as? ReaderError, failure.outcome == "failed" {
                rows[index].status = "Failed"
                rows[index].detail = failure.localizedDescription
            } else {
                rows[index].status = "Unconfirmed"
                rows[index].detail = "Check local tracking refs before another review."
                stopRequested = true
            }
        }
        do {
            try journal.record(rows[index].targets, originId: plan.originId, state: rows[index].status, at: end, report: try? result.get())
        } catch {
            rows[index].detail += " Could not save the final result. Check refs on restart."
            stopRequested = true
        }
        runNext()
    }

    @objc private func doubleClick() {
        if let table = sheet?.changes, table.clickedRow >= 0, table.clickedRow == table.selectedRow { inspect() }
    }

    @objc private func inspect() {
        guard mode == "results", !busy, detail == nil, let sheet,
              rows.indices.contains(selected), rows[selected].changes.indices.contains(sheet.changes.selectedRow) else { return }
        let change = rows[selected].changes[sheet.changes.selectedRow]
        let catalog = self.catalog
        busy = true
        sheet.inspect.isEnabled = false
        sheet.note.stringValue = "Checking the selected commit against this worktree…"
        DispatchQueue.global(qos: .userInitiated).async {
            let result = Result { try change.read(in: catalog) }
            DispatchQueue.main.async {
                self.busy = false
                sheet.inspect.isEnabled = sheet.changes.selectedRow >= 0
                switch result {
                case .success(let info):
                    let detail = CommitDetailSheet(detail: info, location: change.checkout.location,
                                                  onClose: { [weak owner = self] in owner?.closeDetail() })
                    detail.verification.stringValue = "Fetched commit  ·  Git object only"
                    self.detail = detail
                    sheet.note.stringValue = change.folder + "   ·   " + info.sha
                    if !self.offscreen { sheet.window.beginSheet(detail.window) }
                    detail.window.contentView?.layoutSubtreeIfNeeded()
                case .failure:
                    sheet.note.stringValue = "Cannot verify this arrival. Check the current local history in Overview."
                }
                self.settled()
            }
        }
    }

    private func closeDetail() {
        if let detail, !offscreen { sheet?.window.endSheet(detail.window) }
        detail = nil
        settled()
    }

    @objc private func close() { finish(reviewAgain: false) }
    @objc private func retry() { finish(reviewAgain: true) }

    private func finish(reviewAgain: Bool) {
        guard !running, !busy, auth == nil, detail == nil, let sheet, let panel else { return }
        if !offscreen { panel.window.endSheet(sheet.window) }
        self.sheet = nil
        catalog = nil
        discardCredentials()
        rows = []
        if reviewAgain { panel.reviewAfterRefresh = true }
        refresh()
    }
}
