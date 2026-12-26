import AppKit

@MainActor
final class OverviewController: NSObject {
    private let ui: HistoryWindow
    private let offscreen: Bool
    private(set) lazy var fetch = FetchController(offscreen: offscreen)
    private var identities = [Location?]()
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
    }

    func present(paths: [String], viewed: Location?, session: Session,
                 saveWatch: @escaping (SpaceWatch) throws -> Void) {
        guard !paths.isEmpty, !active else { return }
        let rows = paths.map { path in
            SpaceRow(path: path, viewed: viewed?.path.utf8.elementsEqual(path.utf8) == true,
                     pinned: session.target?.path.utf8.elementsEqual(path.utf8) == true)
        }
        identities = rows.map { row in
            if row.pinned { return session.target }
            return session.visits.first { $0.location.path.utf8.elementsEqual(row.path.utf8) }?.location
                ?? session.drafts?.first { $0.location.path.utf8.elementsEqual(row.path.utf8) }?.location
        }
        let panel = OverviewPanel(rows: rows, watch: session.watch ?? SpaceWatch())
        self.panel = panel
        panel.cueSettings = session.cues ?? CueSettings()
        panel.table.openDetails = { [weak self] in self?.inspect() }
        panel.cues.configure.target = self
        panel.cues.configure.action = #selector(openCues)
        fetch.settled = { [weak self] in self?.settled() }
        fetch.refresh = { [weak self] in self?.refresh() }
        panel.fetch.target = self
        panel.fetch.action = #selector(reviewFetch)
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

    @objc private func reviewFetch() {
        guard let panel, detail == nil else { return }
        fetch.review(panel)
    }

    @objc private func refresh() {
        guard !fetch.active, let panel, !panel.reading, detail == nil else { return }
        // At most four tabs. Let a fast checkout report its own state even
        // when another tab cannot be read. Discard replies after dismissal.
        let pending = panel.rows.map { SpaceRow(path: $0.path, viewed: $0.viewed, pinned: $0.pinned) }
        panel.display(pending, complete: false)
        for (index, row) in pending.enumerated() {
            let expected = identities[index]
            DispatchQueue.global(qos: .userInitiated).async { [weak panel] in
                let result = Result { try SpaceSnapshot.read(path: row.path, expected: expected) }
                DispatchQueue.main.async { [weak panel] in
                    guard let panel, panel === self.panel else { return }
                    var rows = panel.rows
                    switch result {
                    case .success(let snapshot):
                        self.identities[index] = snapshot.location
                        rows[index].snapshot = snapshot
                    case .failure(let error):
                        rows[index].error = error.localizedDescription
                    }
                    let complete = rows.allSatisfy { $0.snapshot != nil || $0.error != nil }
                    panel.display(rows, complete: complete)
                    if complete {
                        if panel.reviewAfterRefresh {
                            panel.reviewAfterRefresh = false
                            self.reviewFetch()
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
        panel.reading = true
        panel.message("Checking this commit against local Git…")
        DispatchQueue.global(qos: .userInitiated).async {
            let result = Result { try change.read() }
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
        panel?.cues.invalidate()
        if let panel, !offscreen { ui.window.endSheet(panel.window) }
        panel = nil
        update()
    }
}
