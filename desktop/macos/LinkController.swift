import AppKit

@MainActor
final class LinkController: NSObject {
    private let ui: HistoryWindow
    private let offscreen: Bool
    private var links = WorkLinks()
    private var loadError: String?
    private var current: LinkEndpoint?
    private var direct: LinkEndpoint?
    private var last: LinkEndpoint?
    private var previous: LinkEndpoint?
    private var validation = 0
    private var busy = false
    private var enabled = false
    private(set) var browser: LinkBrowser?
    private(set) var naming: NewLinkSheet?
    var sheet: NSWindow? { naming?.window ?? browser?.window }
    var navigate: (LinkEndpoint) -> Void = { _ in }
    var catalogState: () -> RepoManagerState? = { nil }
    var settled: () -> Void = {}

    init(ui: HistoryWindow, offscreen: Bool) {
        self.ui = ui
        self.offscreen = offscreen
        super.init()
        for (button, action) in [(ui.panel.linkLast, #selector(markLast)), (ui.mark, #selector(mark)), (ui.unmark, #selector(clear)),
                                 (ui.jump, #selector(jump)), (ui.back, #selector(back)),
                                 (ui.linkedWork, #selector(browse))] {
            button.target = self
            button.action = action
        }
    }

    func load() {
        do {
            links = try WorkLinks.load()
            refreshBadges()
        } catch {
            loadError = "Cannot read linked-work.json. Links paused to protect saved data."
        }
        enable(true)
    }

    func checkWorkName(_ name: String) throws {
        if let loadError { throw ReaderError(message: loadError) }
        guard !links.groups.contains(where: { $0.name.lowercased() == name.lowercased() }) else {
            throw ReaderError(message: "That name is already used in Linked Work. Choose another.")
        }
    }

    func publish(_ run: WorkRun, verified: [LinkEndpoint]) throws {
        if let loadError { throw ReaderError(message: loadError) }
        var next = links
        try next.publish(work: run.id, name: run.name, linkedCount: run.linkedCount, verified: verified)
        try next.save()
        links = next
        refreshBadges()
        refresh()
    }

    var groupIDs: Set<UUID> { Set(links.groups.map(\.id)) }

    func openWork(_ id: UUID) -> Bool {
        guard enabled, !busy, sheet == nil, links.groups.contains(where: { $0.id == id }) else { return false }
        openBrowser(focused: id)
        return true
    }

    func enable(_ active: Bool) {
        enabled = active
        refresh()
    }

    func select(_ entry: LogEntry?) {
        current = entry.map { LinkEndpoint(location: $0.source, sha: $0.commit.sha, scope: $0.reference?.scope.live) }
        refresh()
    }

    func lastCommit(_ endpoint: LinkEndpoint?) {
        last = endpoint
        ui.panel.linkLast.isHidden = endpoint == nil
        refresh()
    }

    private func refreshBadges() {
        ui.history.linked = Set(links.groups.flatMap { $0.commits.map(\.id) })
    }

    private func refresh() {
        let active = enabled && !busy && loadError == nil
        let related = current.map(links.containing) ?? []
        let peers = related.flatMap(\.commits).filter { $0.id != current?.id }
        // A commit can participate in multiple tasks with different saved
        // checkouts. Offer a direct jump only for one unambiguous partner.
        direct = peers.count == 1 ? peers.first : nil
        let alreadyMarked = last != nil && links.pending?.id == last?.id
        ui.panel.linkLast.isEnabled = active && last != nil && !alreadyMarked
        ui.panel.linkLast.title = alreadyMarked ? "Marked" : (links.pending == nil ? "Mark" : "Link…")
        ui.panel.linkLast.toolTip = "Use the commit just created on the work target, even while reading another log"
        ui.mark.isEnabled = active && current != nil
        ui.unmark.isHidden = links.pending == nil
        ui.unmark.isEnabled = active
        ui.linkedWork.isEnabled = active && !links.groups.isEmpty
        ui.linkedWork.title = related.isEmpty ? "Linked Work…" : "Related (\(Set(peers.map(\.id)).count))…"
        ui.linkedWork.toolTip = "Browse named groups and manage links on this Mac"
        ui.jump.isHidden = direct == nil || links.pending != nil
        ui.jump.isEnabled = active && direct != nil
        ui.jump.title = "Open Related"
        ui.jump.toolTip = direct?.shortTitle
        ui.back.isHidden = previous == nil
        ui.back.isEnabled = active && previous != nil
        ui.back.toolTip = previous?.shortTitle
        ui.mark.title = links.pending == nil ? "Mark for Link" : "Link to Mark…"
        if let pending = links.pending, pending.id == current?.id {
            ui.mark.title = "Marked"
            ui.mark.isEnabled = false
        }
        let summary: String
        if let loadError {
            summary = loadError
        } else if busy {
            summary = "Checking local history…"
        } else if let first = links.pending {
            summary = "Marked  ·  \(first.shortTitle)    Choose another commit."
        } else if let group = related.first {
            let extra = related.count > 1 ? "  +\(related.count - 1) groups" : ""
            summary = group.name + extra + (direct.map { "   →   " + $0.shortTitle } ?? "")
        } else {
            summary = "Mark a commit, then choose its partner in another log."
        }
        ui.linkSummary.stringValue = summary
        ui.linkSummary.toolTip = summary
        ui.linkSummary.textColor = loadError != nil ? .systemOrange :
            (related.isEmpty && links.pending == nil ? .secondaryLabelColor : .systemTeal)
    }

    // A failed write leaves the current view and the previous group file intact.
    private func edit(_ change: (inout WorkLinks) throws -> Void) throws {
        guard enabled, loadError == nil else { throw ReaderError(message: "Link editing unavailable.") }
        var next = links
        try change(&next)
        try next.save()
        links = next
        refreshBadges()
        refresh()
    }

    private func fail(_ error: Error) {
        if let naming {
            naming.showError(error.localizedDescription)
        } else if let browser {
            browser.showError(error.localizedDescription)
        } else {
            ui.showStatus(error.localizedDescription, warning: true)
        }
        settled()
    }

    // Never turn a stale row, old label or approximate match into a link.
    // Repeat the check on open and on save even after the sheet was populated.
    private func verify(_ endpoints: [LinkEndpoint], then action: @escaping ([EndpointStatus]) throws -> Void) {
        guard !busy else { return }
        let selected = current
        let originalSheet = sheet
        let ticket = validation
        let member = browser?.selected
        naming?.name.isEditable = false
        naming?.save.isEnabled = false
        busy = true
        refresh()
        let catalog = catalogState()
        DispatchQueue.global(qos: .userInitiated).async {
            let result = Result {
                try endpoints.map { endpoint -> EndpointStatus in
                    let status = try endpoint.locate(in: catalog)
                    try status.requireAvailable(endpoint)
                    return status
                }
            }
            DispatchQueue.main.async {
                self.busy = false
                self.naming?.name.isEditable = true
                self.naming?.save.isEnabled = true
                self.refresh()
                guard self.sheet === originalSheet, self.current == selected, self.enabled,
                      self.validation == ticket, self.browser?.selected == member else { return }
                do { try action(result.get()) }
                catch { self.fail(error) }
            }
        }
    }

    @objc func mark() {
        guard ui.mark.isEnabled, let current, sheet == nil else { return }
        use(current)
    }

    @objc private func markLast() {
        guard ui.panel.linkLast.isEnabled, let last, sheet == nil else { return }
        use(last)
    }

    private func use(_ endpoint: LinkEndpoint) {
        if let first = links.pending {
            verify([first, endpoint]) { checks in
                self.newGroup(first, endpoint, checks)
            }
        } else {
            verify([endpoint]) { _ in
                try self.edit { $0.pending = endpoint }
                self.settled()
            }
        }
    }

    @objc private func clear() {
        guard ui.unmark.isEnabled, sheet == nil else { return }
        do {
            try edit { $0.pending = nil }
            settled()
        } catch { fail(error) }
    }

    private func show(_ window: NSWindow) {
        if !offscreen { ui.window.beginSheet(window) }
        window.contentView?.layoutSubtreeIfNeeded()
    }

    private func dismiss() {
        closeSheet()
        settled()
    }

    private func closeSheet() {
        validation += 1
        if let sheet, !offscreen { ui.window.endSheet(sheet) }
        browser = nil
        naming = nil
        refresh()
    }

    private func newGroup(_ first: LinkEndpoint, _ second: LinkEndpoint, _ checks: [EndpointStatus]) {
        let form = NewLinkSheet(first: first, second: second, checks: checks,
            onCreate: { [weak self] name in
                self?.verify([first, second]) { [weak self] latest in
                    guard let self else { return }
                    guard latest.map(\.branch) == checks.map(\.branch) else {
                        throw ReaderError(message: "A branch changed. Cancel and reopen to check both endpoints.")
                    }
                    try self.edit { try $0.create(name, second: second) }
                    self.closeSheet()
                    self.ui.showStatus("Saved a two-way link on this Mac.")
                    self.settled()
                }
            },
            onCancel: { [weak self] in self?.dismiss() })
        naming = form
        show(form.window)
        settled()
    }

    @objc func browse() {
        guard ui.linkedWork.isEnabled, sheet == nil else { return }
        openBrowser(focused: nil)
    }

    private func openBrowser(focused: UUID?) {
        let panel = LinkBrowser(groups: links.groups, current: current, focused: focused,
            onClose: { [weak self] in self?.dismiss() },
            onOpen: { [weak self] endpoint in self?.visit(endpoint, returning: false) },
            onAdd: { [weak self] id in
                guard let self, let current = self.current else { return }
                self.verify([current]) { [weak self] _ in
                    self?.modify(id) { $0.include(current, in: id) }
                }
            },
            onRemove: { [weak self] id, endpoint in
                self?.modify(id) { $0.unlink(endpoint, from: id) }
            },
            onRename: { [weak self] id, name in
                self?.modify(id) { $0.changeName(id, to: name) }
            })
        panel.onGroupChange = { [weak self] in self?.checkGroup() }
        browser = panel
        show(panel.window)
        checkGroup()
    }

    private func modify(_ id: UUID, change: (inout WorkLinks) -> Void) {
        guard !busy else { return }
        do {
            try edit(change)
            closeSheet()
            if links.groups.isEmpty {
                ui.showStatus("Local links removed. Git history is unchanged.")
                settled()
            } else {
                openBrowser(focused: id)
            }
        } catch { fail(error) }
    }

    // Only the chosen group is inspected. A slow response for another group
    // cannot replace its results or authorize navigation.
    private func checkGroup() {
        guard let panel = browser else { return }
        validation += 1
        let ticket = validation
        checkMember(in: panel.rows, index: 0, ticket: ticket)
    }

    private func checkMember(in endpoints: [LinkEndpoint], index: Int, ticket: Int) {
        guard endpoints.indices.contains(index) else {
            settled()
            return
        }
        let endpoint = endpoints[index]
        let catalog = catalogState()
        DispatchQueue.global(qos: .userInitiated).async {
            let status = (try? endpoint.locate(in: catalog)) ?? EndpointStatus(state: "error", subject: nil, head: nil, branch: nil)
            DispatchQueue.main.async {
                guard self.validation == ticket, let panel = self.browser else { return }
                panel.update(endpoint, status: status)
                self.checkMember(in: endpoints, index: index + 1, ticket: ticket)
            }
        }
    }

    @objc private func jump() {
        guard ui.jump.isEnabled, let direct else { return }
        visit(direct, returning: false)
    }

    @objc private func back() {
        guard ui.back.isEnabled, let previous else { return }
        visit(previous, returning: true)
    }

    private func visit(_ endpoint: LinkEndpoint, returning: Bool) {
        let origin = current
        verify([endpoint]) { _ in
            self.closeSheet()
            self.previous = returning ? nil : origin
            self.navigate(endpoint)
        }
    }
}
