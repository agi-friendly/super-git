import AppKit

private final class CandidateTable: NSTableView {
    override func keyDown(with event: NSEvent) {
        guard isEnabled, event.charactersIgnoringModifiers == " ", selectedRow >= 0,
              let box = view(atColumn: 0, row: selectedRow, makeIfNecessary: true) as? NSButton else {
            super.keyDown(with: event)
            return
        }
        if box.isEnabled { box.performClick(nil) }
    }
}

@MainActor
final class DiscoveryPanel: NSObject, NSTableViewDataSource, NSTableViewDelegate {
    let table: NSTableView = CandidateTable()
    let summary = label("Checking the selected folders…", size: 15, weight: .semibold)
    let note = label("", size: 12, weight: .medium, color: .secondaryLabelColor)
    let roots: [ScanRoot]
    let stop = NSButton(title: "Stop", target: nil, action: nil)
    let back = NSButton(title: "Back", target: nil, action: nil)
    let remember = NSButton(title: "Remember Roots", target: nil, action: nil)
    let register = NSButton(title: "Register Selected", target: nil, action: nil)
    let selectAll = NSButton(checkboxWithTitle: "Select new worktrees", target: nil, action: nil)
    private let window: NSWindow
    private let manager: NSView
    private let initial: RepoManagerState
    private let known: [Location]
    private let progress = NSProgressIndicator()
    private let detail = label("", size: 13, weight: .medium)
    private let fullPath = label("", size: 12, color: .secondaryLabelColor)
    private var job: ScanControl?
    private(set) var result: DiscoveryScan?
    private(set) var selected = IndexSet()
    var onFinish: (RepoManagerState?, String?) throws -> Void = { _, _ in }
    var settled: () -> Void = {}

    init(window: NSWindow, roots: [ScanRoot], state: RepoManagerState, known: [Location]) {
        self.window = window
        self.manager = window.contentView!
        self.roots = roots
        self.initial = state
        self.known = known
        super.init()
        configure()
    }

    private func row(_ views: [NSView]) -> NSStackView {
        let stack = NSStackView(views: views)
        stack.distribution = .fill
        stack.spacing = 12
        stack.detachesHiddenViews = true
        return stack
    }

    private func configure() {
        window.makeFirstResponder(nil)
        window.title = "Find Repositories"
        for (button, action) in [(back, #selector(closePanel)), (stop, #selector(cancel)),
                                 (remember, #selector(save)), (register, #selector(save)),
                                 (selectAll, #selector(toggleAll))] {
            button.target = self
            button.action = action
        }
        register.bezelColor = .controlAccentColor
        register.toolTip = "Recheck the selected worktrees, register only those folders and remember these roots."
        remember.toolTip = "Keep these locations for manual rescans without adding any worktrees."
        progress.style = .spinning
        progress.controlSize = .small
        progress.isDisplayedWhenStopped = false
        let title = row([label("Find Repositories", size: 22, weight: .bold), NSView(), back])
        // The search covers every chosen root. A pop-up here would imply
        // that changing its selection also changes the scope of registration.
        let locations = NSTextView()
        locations.isEditable = false
        locations.isRichText = false
        locations.drawsBackground = false
        locations.autoresizingMask = [.width]
        locations.textContainer?.widthTracksTextView = true
        locations.font = .systemFont(ofSize: 13)
        locations.string = roots.map(\.path).joined(separator: "\n")
        locations.setAccessibilityLabel("Selected search roots")
        let paths = NSScrollView()
        paths.drawsBackground = false
        paths.documentView = locations
        paths.hasVerticalScroller = true
        paths.autohidesScrollers = true
        paths.heightAnchor.constraint(equalToConstant: CGFloat(min(roots.count, 3) * 18 + 4)).isActive = true
        let rootCount = label("Search roots  ·  \(roots.count)", weight: .semibold)
        rootCount.setContentCompressionResistancePriority(.required, for: .horizontal)
        let scope = row([rootCount, paths])
        scope.alignment = .top
        let limits = label("Local only   ·   5 levels   ·   2,000 folders and 20,000 entries per root   ·   100 checkouts   ·   15 seconds",
                           size: 12, color: .secondaryLabelColor)
        let indicators = row([progress, summary, NSView(), stop])
        table.headerView = nil
        table.style = .plain
        table.rowHeight = 49
        table.usesAlternatingRowBackgroundColors = true
        table.setAccessibilityLabel("Discovered worktrees and skipped folders")
        let columns: [(String, CGFloat)] = [("State", 158), ("Folder", 510), ("Details", 350)]
        for (id, width) in columns {
            let column = NSTableColumn(identifier: NSUserInterfaceItemIdentifier(id))
            column.resizingMask = id == "State" ? [] : .autoresizingMask
            column.minWidth = id == "State" ? width : 280
            column.width = width
            table.addTableColumn(column)
        }
        table.columnAutoresizingStyle = .uniformColumnAutoresizingStyle
        table.delegate = self
        table.dataSource = self
        let scroll = NSScrollView()
        scroll.documentView = table
        scroll.hasVerticalScroller = true
        scroll.autohidesScrollers = true
        scroll.borderType = .bezelBorder
        scroll.setContentHuggingPriority(.defaultLow, for: .vertical)
        for field in [detail, fullPath, note, summary] { field.isSelectable = true }
        fullPath.lineBreakMode = .byTruncatingHead
        selectAll.allowsMixedState = true
        let footer = row([selectAll, NSView(), remember, register])
        let body = Surface(views: [title, scope, limits, indicators, scroll, detail, fullPath, note, footer])
        body.orientation = .vertical
        body.alignment = .leading
        body.distribution = .fill
        body.spacing = 12
        body.edgeInsets = NSEdgeInsets(top: 18, left: 20, bottom: 18, right: 20)
        for item in body.arrangedSubviews {
            item.widthAnchor.constraint(equalTo: body.widthAnchor, constant: -40).isActive = true
        }
        window.contentView = body
        window.makeFirstResponder(table)
    }

    private func message(_ text: String, warning: Bool = false) {
        note.stringValue = text
        note.toolTip = text
        note.textColor = warning ? .systemOrange : .secondaryLabelColor
    }

    private func busy(_ job: ScanControl?) {
        self.job = job
        let running = job != nil
        if running { progress.startAnimation(nil) } else { progress.stopAnimation(nil) }
        back.isEnabled = !running
        stop.isHidden = !running
        stop.isEnabled = running
        table.isEnabled = !running
        back.keyEquivalent = running ? "" : "\u{1b}"
        stop.keyEquivalent = running ? "\u{1b}" : ""
        controls()
    }

    private func controls() {
        let candidates = result?.rows.filter(\.selectable).count ?? 0
        let ready = job == nil && result?.cancelled == false
        selectAll.isEnabled = ready && candidates > 0
        selectAll.title = candidates == 0 ? "Select new worktrees" : "Select new worktrees (\(selected.count) of \(candidates))"
        selectAll.state = selected.isEmpty ? .off : selected.count == candidates ? .on : .mixed
        register.title = selected.isEmpty ? "Register Selected" : "Register Selected (\(selected.count))"
        register.isEnabled = ready && !selected.isEmpty
        let previous = initial.scanRoots ?? []
        remember.isEnabled = ready && selected.isEmpty && result?.roots.contains(where: { !previous.contains($0) }) == true
    }

    func start() {
        let control = ScanControl()
        busy(control)
        message("Stops at the first checkout. Hidden, dependency and build folders are skipped. No links are followed.")
        let roots = self.roots
        let initial = self.initial
        let known = self.known
        DispatchQueue.global(qos: .userInitiated).async { [weak self] in
            let review = DiscoveryScan(requested: roots, state: initial, known: known, control: control) { count, path in
                DispatchQueue.main.async {
                    guard let self, self.job === control, !control.stopped else { return }
                    self.summary.stringValue = "\(count) folders checked"
                    self.fullPath.stringValue = path
                }
            }
            DispatchQueue.main.async {
                guard let self, self.job === control else { return }
                var scan = review
                scan.recordStop(control)
                self.result = scan
                self.busy(nil)
                let added = scan.rows.filter(\.selectable).count
                let existing = scan.rows.filter { $0.status == "Registered" }.count
                let prefix = scan.partial.map { "Partial · " + $0 + "   ·   " } ?? ""
                self.summary.stringValue = prefix + "\(added) new   ·   \(existing) registered   ·   \(scan.issues) skipped   ·   \(scan.directories) folders"
                self.summary.toolTip = self.summary.stringValue
                self.summary.textColor = scan.partial == nil ? .labelColor : .systemOrange
                self.fullPath.stringValue = ""
                if scan.cancelled {
                    self.message("Search stopped. Nothing was saved. Go back to start another search.", warning: true)
                } else if let partial = scan.partial {
                    self.message(partial + ". Registration is limited to verified matches. Try a narrower folder.", warning: true)
                } else {
                    self.message("Only checked worktrees will be registered. Roots are kept for manual rescans. Open Tabs and Work Target stay unchanged.")
                }
                if scan.issues > 100 {
                    self.message("Showing the first 100 issues. Use a narrower search to review the rest.", warning: true)
                }
                self.table.reloadData()
                if !scan.rows.isEmpty {
                    self.table.selectRowIndexes([0], byExtendingSelection: false)
                } else {
                    self.detail.stringValue = "No worktrees found within this search."
                }
                self.settled()
            }
        }
    }

    @objc private func cancel() {
        job?.cancel()
        stop.isEnabled = false
        summary.stringValue = "Stopping…"
    }

    @objc private func toggleAll() {
        guard let result, selectAll.isEnabled else { return }
        let all = IndexSet(result.rows.indices.filter { result.rows[$0].selectable })
        selected = selected == all ? [] : all
        table.reloadData()
        controls()
    }

    @objc private func toggle(_ sender: NSButton) {
        guard let result, job == nil, result.rows.indices.contains(sender.tag),
              result.rows[sender.tag].selectable, !result.cancelled else { return }
        if sender.state == .on { selected.insert(sender.tag) } else { selected.remove(sender.tag) }
        table.selectRowIndexes([sender.tag], byExtendingSelection: false)
        controls()
    }

    @objc private func closePanel() {
        guard job == nil else { return }
        try? onFinish(nil, nil)
    }

    func restoreManager() {
        window.contentView = manager
        window.title = "Repo Manager"
    }

    @objc private func save(_ sender: NSButton) {
        guard job == nil, sender.isEnabled, let result else { return }
        let picks = selected
        let control = ScanControl()
        let state = initial
        busy(control)
        summary.stringValue = "Rechecking folders before saving…"
        DispatchQueue.global(qos: .userInitiated).async { [weak self] in
            let outcome = Result { try result.applying(picks, to: state, control: control) }
            DispatchQueue.main.async {
                guard let self, self.job === control else { return }
                self.busy(nil)
                do {
                    let next = try outcome.get()
                    guard !control.stopped else { throw ReaderError(message: "Verification stopped.") }
                    try self.onFinish(next, picks.first.map { result.rows[$0].path })
                } catch {
                    self.summary.stringValue = "Nothing saved"
                    self.message(error.localizedDescription, warning: true)
                    self.settled()
                }
            }
        }
    }

    func numberOfRows(in tableView: NSTableView) -> Int { result?.rows.count ?? 0 }

    func tableViewSelectionDidChange(_ notification: Notification) {
        let i = table.selectedRow
        guard let rows = result?.rows, rows.indices.contains(i) else { return }
        let row = rows[i]
        fullPath.stringValue = row.path
        fullPath.toolTip = row.path
        detail.stringValue = row.status + "  ·  " + row.detail
        detail.toolTip = detail.stringValue
    }

    func tableView(_ tableView: NSTableView, viewFor column: NSTableColumn?, row: Int) -> NSView? {
        guard let item = result?.rows[row] else { return nil }
        switch column?.identifier.rawValue {
        case "State":
            if item.selectable {
                let box = NSButton(checkboxWithTitle: "Register", target: self, action: #selector(toggle(_:)))
                box.tag = row
                box.state = selected.contains(row) ? .on : .off
                box.isEnabled = job == nil && result?.cancelled == false
                box.setAccessibilityLabel("Register " + item.path)
                return box
            }
            let badge = label(item.status, weight: .medium,
                              color: item.status == "Registered" ? .secondaryLabelColor : .systemOrange)
            return badge
        case "Folder":
            let title = label(URL(fileURLWithPath: item.path).lastPathComponent, size: 14, weight: .semibold)
            let path = label(item.path, size: 11, color: .secondaryLabelColor)
            path.lineBreakMode = .byTruncatingHead
            let cell = NSStackView(views: [title, path])
            cell.alignment = .leading
            cell.orientation = .vertical
            cell.spacing = 2
            for field in [title, path] { field.widthAnchor.constraint(equalTo: cell.widthAnchor).isActive = true }
            cell.toolTip = item.path
            return cell
        default:
            let text = label(item.detail, color: item.entry == nil ? .secondaryLabelColor : .systemBlue)
            text.toolTip = item.detail
            text.lineBreakMode = .byTruncatingTail
            return text
        }
    }
}
