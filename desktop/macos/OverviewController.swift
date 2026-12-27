import AppKit

@MainActor
final class OverviewController: NSObject {
    private let ui: HistoryWindow
    private let offscreen: Bool
    private(set) lazy var fetch = FetchController(offscreen: offscreen)
    private let reads = OperationQueue()
    private var identities = [Result<Location?, Error>]()
    private var catalog: RepoManagerState?
    private(set) var panel: OverviewPanel?
    private(set) var detail: CommitDetailSheet?
    var active: Bool { panel != nil }
    var editCues: () -> Void = {}
    var update: () -> Void = {}
    var settled: () -> Void = {}
    var openLog: (Location) -> Void = { _ in }

    init(ui: HistoryWindow, offscreen: Bool) {
        self.ui = ui
        self.offscreen = offscreen
        super.init()
        // A larger Open Tabs list must not fan out into dozens of Git helpers.
        reads.maxConcurrentOperationCount = 4
        reads.qualityOfService = .userInitiated
    }

    func present(paths: [String], viewed: Location?, session: Session,
                 reviewFetch: Bool = false, saveWatch: @escaping (SpaceWatch) throws -> Void) {
        guard !paths.isEmpty, !active else { return }
        let rows = paths.map { path in
            SpaceRow(path: path, viewed: viewed?.path.utf8.elementsEqual(path.utf8) == true,
                     pinned: session.target?.path.utf8.elementsEqual(path.utf8) == true)
        }
        // A registered but unopened worktree already has an identity. Never
        // accept a replacement checkout on the strength of a saved path.
        catalog = session.manager
        var known = session.manager?.locations ?? []
        if let viewed { known.append(viewed) }
        known += session.visits.map(\.location)
        known += session.drafts?.map(\.location) ?? []
        if let target = session.target { known.append(target) }
        identities = rows.map { row in
            let matches = known.filter { $0.path.utf8.elementsEqual(row.path.utf8) }
            guard !matches.isEmpty else { return .success(nil) }
            // Legacy matches can lack a generation. Always compare against
            // a bound member so a legacy record cannot mask two distinct IDs.
            guard let first = matches.first(where: { $0.memberId?.isEmpty == false }) else {
                return .failure(ReaderError(message: "Older checkout identity. Reopen the folder explicitly."))
            }
            guard matches.allSatisfy({ first.sameWorktree(as: $0) }) else {
                return .failure(ReaderError(message: "Saved checkout identities disagree. Check this folder in Repo Manager."))
            }
            return .success(first)
        }
        let panel = OverviewPanel(rows: rows, watch: session.watch ?? SpaceWatch())
        self.panel = panel
        // The shortcut only requests a fresh offline review. Reuse the same
        // one-shot path as Review Fetch Again, without carrying approvals.
        panel.reviewAfterRefresh = reviewFetch
        panel.cueSettings = session.cues ?? CueSettings()
        panel.cues.catalogState = { [weak self] in self?.catalog }
        panel.table.openDetails = { [weak self] in self?.inspect() }
        panel.cues.configure.target = self
        panel.cues.configure.action = #selector(openCues)
        fetch.settled = { [weak self] in self?.settled() }
        fetch.refresh = { [weak self] in self?.refresh() }
        panel.fetch.target = self
        panel.fetch.action = #selector(showFetchReview)
        panel.saveWatch = saveWatch
        panel.worktrees.onOpen = { [weak self] in self?.navigate() }
        for (button, action) in [(panel.close, #selector(dismiss)), (panel.refresh, #selector(refresh)),
                                 (panel.open, #selector(navigate)), (panel.inspect, #selector(inspect))] {
            button.target = self
            button.action = action
        }
        panel.table.target = self
        panel.table.doubleAction = #selector(doubleClick)
        update()
        if !offscreen { ui.window.beginSheet(panel.window) }
        refresh()
    }

    @objc private func openCues() {
        guard !fetch.active, detail == nil, panel?.cues.configure.isEnabled == true else { return }
        editCues()
    }

    @objc private func showFetchReview() {
        guard let panel, detail == nil else { return }
        fetch.review(panel, catalog: catalog)
    }

    @objc private func refresh() {
        guard !fetch.active, let panel, !panel.reading, detail == nil else { return }
        // Keep positions in tab order even when faster checkouts finish first.
        let pending = panel.rows.map { SpaceRow(path: $0.path, viewed: $0.viewed, pinned: $0.pinned) }
        panel.display(pending, complete: false)
        let catalog = self.catalog
        for (index, row) in pending.enumerated() {
            let expected = identities[index]
            reads.addOperation { [weak panel] in
                let result = Result { try SpaceSnapshot.read(path: row.path, expected: expected.get(), catalog: catalog) }
                DispatchQueue.main.async { [weak panel] in
                    guard let panel, panel === self.panel else { return }
                    var rows = panel.rows
                    switch result {
                    case .success(let snapshot):
                        self.identities[index] = .success(snapshot.location)
                        rows[index].snapshot = snapshot
                    case .failure(let error):
                        rows[index].error = error.localizedDescription
                    }
                    let complete = rows.allSatisfy { $0.snapshot != nil || $0.error != nil }
                    panel.display(rows, complete: complete)
                    if complete {
                        if panel.reviewAfterRefresh {
                            panel.reviewAfterRefresh = false
                            self.showFetchReview()
                        } else {
                            self.settled()
                        }
                    }
                }
            }
        }
    }

    @objc private func doubleClick() {
        guard let table = panel?.table, table.clickedRow >= 0, table.clickedRow == table.selectedRow else { return }
        inspect()
    }

    @objc private func inspect() {
        guard !fetch.active, let panel, panel.inspect.isEnabled, detail == nil, let change = panel.change else { return }
        let focus = panel.cues.focused?.paths.first
        let catalog = self.catalog
        panel.reading = true
        panel.message("Checking this commit against local Git…")
        DispatchQueue.global(qos: .userInitiated).async {
            let result = Result { try change.read(in: catalog) }
            DispatchQueue.main.async {
                guard panel === self.panel else { return }
                panel.reading = false
                switch result {
                case .success(let info):
                    let sheet = CommitDetailSheet(detail: info, location: change.checkout.location,
                                                  onClose: { [weak owner = self] in owner?.closeDetail() })
                    sheet.focus(path: focus)
                    if change.incoming {
                        sheet.verification.stringValue = change.checkout.tracking == "remote"
                            ? "Remote-tracking ref  ·  Server not checked" : "Local upstream branch"
                    }
                    panel.showRow()
                    self.detail = sheet
                    if !self.offscreen { panel.window.beginSheet(sheet.window) }
                    sheet.window.contentView?.layoutSubtreeIfNeeded()
                case .failure(let error):
                    panel.message("Cannot inspect. " + error.localizedDescription, warning: true)
                }
                self.settled()
            }
        }
    }

    private func closeDetail() {
        if let detail, !offscreen { panel?.window.endSheet(detail.window) }
        detail = nil
        settled()
    }

    @objc private func navigate() {
        guard !fetch.active, let panel, panel.open.isEnabled, detail == nil,
              let checkout = panel.rows[panel.selected].snapshot else { return }
        close()
        openLog(checkout.location)
    }

    @objc private func dismiss() {
        guard !fetch.active, detail == nil else { return }
        close()
        settled()
    }

    private func close() {
        reads.cancelAllOperations()
        panel?.cues.invalidate()
        if let panel, !offscreen { ui.window.endSheet(panel.window) }
        panel = nil
        catalog = nil
        update()
    }
}
