import AppKit

// History can inspect evidence or navigate. It never owns a write request,
// approval or retry. Only the live Work Commit controller can resume a run.
@MainActor
final class HistoryController: NSObject {
    private let ui: HistoryWindow
    private let links: LinkController
    private let work: WorkController
    private let offscreen: Bool
    private var busy = false
    private(set) var browser: HistoryBrowser?
    private(set) var detail: CommitDetailSheet?
    var active: Bool { busy || browser != nil || detail != nil }
    var update: () -> Void = {}
    var catalogState: () -> RepoManagerState? = { nil }
    var settled: () -> Void = {}
    var resume: () -> Void = {}
    var openLog: (LinkEndpoint) -> Void = { _ in }

    init(ui: HistoryWindow, links: LinkController, work: WorkController, offscreen: Bool) {
        self.ui = ui
        self.links = links
        self.work = work
        self.offscreen = offscreen
        super.init()
        ui.past.target = self
        ui.past.action = #selector(browse)
        ui.inspect.target = self
        ui.inspect.action = #selector(inspectLog)
        ui.history.table.openDetails = { [weak self] in self?.inspectLog() }
        ui.history.table.target = self
        ui.history.table.doubleAction = #selector(doubleClick)
    }

    @objc func browse() {
        guard !active, links.sheet == nil, ui.past.isEnabled else { return }
        busy = true
        update()
        DispatchQueue.global(qos: .userInitiated).async {
            let catalog = Result { try WorkCatalog.load() }
            DispatchQueue.main.async {
                self.busy = false
                do {
                    let panel = HistoryBrowser(catalog: try catalog.get(), activeID: self.work.run?.id,
                                               linkIDs: self.links.groupIDs)
                    for (button, action) in [(panel.close, #selector(self.dismiss)),
                                             (panel.inspect, #selector(self.inspectResult)),
                                             (panel.open, #selector(self.openResult)),
                                             (panel.linked, #selector(self.openLinks)),
                                             (panel.resume, #selector(self.continueWork))] {
                        button.target = self
                        button.action = action
                    }
                    self.browser = panel
                    if !self.offscreen { self.ui.window.beginSheet(panel.window) }
                    panel.window.contentView?.layoutSubtreeIfNeeded()
                } catch {
                    self.ui.showStatus("Cannot load local work history. " + error.localizedDescription, warning: true)
                }
                self.update()
                self.settled()
            }
        }
    }

    private func closeBrowser() {
        if let browser, !offscreen { ui.window.endSheet(browser.window) }
        browser = nil
        update()
    }

    @objc private func dismiss() {
        guard !busy, detail == nil else { return }
        closeBrowser()
        settled()
    }

    @objc private func continueWork() {
        guard !busy, let item = browser?.record, item.active, item.run.id == work.run?.id else { return }
        closeBrowser()
        resume()
    }

    @objc private func openLinks() {
        guard !busy, let id = browser?.record?.run.id else { return }
        closeBrowser()
        if !links.openWork(id) {
            ui.showStatus("This group is no longer available.", warning: true)
            settled()
        }
    }

    @objc private func doubleClick() {
        if ui.history.table.clickedRow >= 0 { inspectLog() }
    }

    @objc private func inspectLog() {
        let row = ui.history.table.selectedRow
        guard !active, links.sheet == nil, ui.inspect.isEnabled, ui.history.table.numberOfSelectedRows == 1, ui.history.entries.indices.contains(row) else { return }
        let selected = ui.history.entries[row]
        read(LinkEndpoint(location: selected.source, sha: selected.commit.sha), proof: nil, navigate: false,
             reference: selected.reference)
    }

    @objc private func inspectResult() { checkResult(navigate: false) }
    @objc private func openResult() { checkResult(navigate: true) }

    private func checkResult(navigate: Bool) {
        guard !busy, detail == nil, let run = browser?.record?.run, let target = browser?.target,
              target.status == .succeeded, let receipt = target.receipt else { return }
        let proof = CommitDetail.Proof(workId: run.id, planId: receipt.planId, parent: receipt.parent,
                                       branch: receipt.branch, tree: receipt.tree)
        read(LinkEndpoint(location: target.location, sha: receipt.commit), proof: proof, navigate: navigate)
    }

    private func read(_ endpoint: LinkEndpoint, proof: CommitDetail.Proof?, navigate: Bool,
                      reference: RefQuery? = nil) {
        busy = true
        let focus = browser == nil ? ui.history.cues.focused?.paths.first : nil
        let id = browser?.record?.run.id
        let target = browser?.target
        browser?.setBusy(true)
        browser?.message("Checking the saved receipt against local Git…")
        update()
        let catalog = catalogState()
        DispatchQueue.global(qos: .userInitiated).async {
            let result = Result {
                let info = try reference?.details(in: catalog) ?? CommitDetail.read(endpoint, proof: proof, catalog: catalog)
                if let target { try info.checkSelection(target) }
                return info
            }
            DispatchQueue.main.async {
                self.busy = false
                self.browser?.setBusy(false)
                self.update()
                // Selection may change through a keyboard shortcut while
                // Git is reading the patch. Never reveal the previous row.
                if id == nil {
                    let log = self.ui.history
                    let row = log.table.selectedRow
                    guard log.table.numberOfSelectedRows == 1, log.entries.indices.contains(row),
                          log.entries[row].source.sameWorktree(as: endpoint.location),
                          log.entries[row].commit.sha == endpoint.sha,
                          log.entries[row].reference?.scope == reference?.scope else {
                        self.settled()
                        return
                    }
                }
                if let id, self.browser?.record?.run.id != id || self.browser?.target?.receipt?.commit != endpoint.sha {
                    self.settled()
                    return
                }
                switch result {
                case .success(let info):
                    if navigate {
                        self.closeBrowser()
                        self.openLog(endpoint)
                        return
                    }
                    self.browser?.message("Verified this receipt, commit, tree and parent against local Git.")
                    let sheet = CommitDetailSheet(detail: info, location: endpoint.location,
                                                  onClose: { [weak owner = self] in owner?.closeDetail() })
                    if let reference {
                        sheet.verification.stringValue = "Local history  ·  " + reference.scope.title
                        sheet.verification.toolTip = reference.scope.key
                    }
                    sheet.focus(path: focus)
                    self.detail = sheet
                    self.update()
                    if !self.offscreen { (self.browser?.window ?? self.ui.window).beginSheet(sheet.window) }
                    sheet.window.contentView?.layoutSubtreeIfNeeded()
                case .failure(let error):
                    if let browser = self.browser {
                        browser.message("Unverified. " + error.localizedDescription, warning: true)
                    } else {
                        self.ui.showStatus("Cannot inspect this commit. " + error.localizedDescription, warning: true)
                    }
                }
                self.settled()
            }
        }
    }

    private func closeDetail() {
        if let detail, !offscreen { (browser?.window ?? ui.window).endSheet(detail.window) }
        detail = nil
        update()
        settled()
    }
}
