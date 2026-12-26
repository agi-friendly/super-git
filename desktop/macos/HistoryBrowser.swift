import AppKit

@MainActor
final class HistoryBrowser: NSObject, NSTableViewDelegate, NSTableViewDataSource {
    let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 1080, height: 700),
                          styleMask: [.titled, .resizable], backing: .buffered, defer: false)
    let search = NSSearchField()
    let period = NSPopUpButton()
    let filter = NSPopUpButton()
    let workTable = NSTableView()
    let repoTable = NSTableView()
    let section = NSSegmentedControl(labels: ["Activity", "Git commands", "Selected files"],
                                     trackingMode: .selectOne, target: nil, action: nil)
    let commandFilter = NSSearchField()
    let oneRepo = NSButton(checkboxWithTitle: "Selected repository", target: nil, action: nil)
    let text = NSTextView()
    let notice = label("", weight: .medium)
    let close = NSButton(title: "Close", target: nil, action: nil)
    let resume = NSButton(title: "Continue in Work Commit…", target: nil, action: nil)
    let linked = NSButton(title: "Open Linked Work", target: nil, action: nil)
    let inspect = NSButton(title: "Verify & Inspect…", target: nil, action: nil)
    let open = NSButton(title: "Open in Log", target: nil, action: nil)
    private let count = label("", color: .secondaryLabelColor)
    private let title = label("", size: 17, weight: .semibold)
    private let caption = label("", size: 12, color: .secondaryLabelColor)
    private let sha = label("")
    private let catalog: WorkCatalog
    private let activeID: UUID?
    private let linkIDs: Set<UUID>
    private var updating = false
    private var busy = false
    private(set) var matches = [WorkRecord]()
    private let clock: DateFormatter = {
        let date = DateFormatter()
        date.dateFormat = "yyyy-MM-dd HH:mm:ss"
        return date
    }()

    var record: WorkRecord? {
        let row = workTable.selectedRow
        return matches.indices.contains(row) ? matches[row] : nil
    }
    var target: WorkTarget? {
        guard let run = record?.run, run.targets.indices.contains(repoTable.selectedRow) else { return nil }
        return run.targets[repoTable.selectedRow]
    }

    init(catalog: WorkCatalog, activeID: UUID?, linkIDs: Set<UUID>) {
        self.catalog = catalog
        self.activeID = activeID
        self.linkIDs = linkIDs
        super.init()
        window.title = "Work History"
        window.isReleasedWhenClosed = false
        window.isRestorable = false
        window.contentMinSize = NSSize(width: 980, height: 620)
        search.placeholderString = "Find work, repository, branch, message, file, SHA or command"
        search.setAccessibilityLabel("Search local work history")
        search.sendsSearchStringImmediately = true
        period.addItems(withTitles: ["All dates", "Today", "Last 7 days", "Last week", "Last 30 days"])
        filter.addItems(withTitles: ["All work", "Active", "Archived", "Needs attention", "Had issues", "Completed"])
        for control in [search, period, filter] {
            control.target = self
            control.action = #selector(refresh)
        }
        for control in [section, oneRepo] {
            control.target = self
            control.action = #selector(showEvents)
        }
        close.keyEquivalent = "\u{1b}"
        commandFilter.placeholderString = "Filter Git commands"
        commandFilter.target = self
        commandFilter.action = #selector(showEvents)
        commandFilter.sendsSearchStringImmediately = true
        commandFilter.widthAnchor.constraint(equalToConstant: 152).isActive = true
        commandFilter.isHidden = true
        section.selectedSegment = 0
        sha.isSelectable = true
        sha.font = .monospacedSystemFont(ofSize: 12, weight: .regular)
        caption.isSelectable = true
        for item in [search, title, notice, caption, sha] {
            item.setContentHuggingPriority(.defaultLow, for: .horizontal)
        }
        let heading = label("Work History", size: 21, weight: .semibold)
        let hint = label("Local records  ·  Opening history never repeats a Git operation.", color: .secondaryLabelColor)
        let left = list(workTable, title: "Tasks", height: 70)
        left.widthAnchor.constraint(equalToConstant: 302).isActive = true
        let repos = list(repoTable, title: "Targets recorded for this work", height: 43)
        repos.heightAnchor.constraint(equalToConstant: 176).isActive = true
        let events = NSScrollView()
        events.hasVerticalScroller = true
        events.autohidesScrollers = true
        events.borderType = .bezelBorder
        events.setContentHuggingPriority(.defaultLow, for: .vertical)
        text.isEditable = false
        text.isSelectable = true
        text.font = .monospacedSystemFont(ofSize: 12, weight: .regular)
        text.autoresizingMask = [.width]
        text.textContainer?.widthTracksTextView = true
        text.textContainerInset = NSSize(width: 6, height: 8)
        text.setAccessibilityLabel("Recorded activity")
        events.documentView = text
        let right = column([title, caption, repos, sha, line([section, NSView(), commandFilter, oneRepo]), events])
        let body = line([left, right])
        for view in [left, right] { view.heightAnchor.constraint(equalTo: body.heightAnchor).isActive = true }
        window.contentView = column([line([heading, hint, NSView(), count]), line([search, period, filter]),
                                     body, notice, line([close, NSView(), linked, resume, open, inspect])], margin: 18)
        window.setContentSize(NSSize(width: 1080, height: 700))
        window.initialFirstResponder = search
        refresh()
    }

    private func line(_ items: [NSView]) -> NSStackView {
        let stack = NSStackView(views: items)
        stack.distribution = .fill
        stack.spacing = 10
        return stack
    }

    private func column(_ items: [NSView], margin: CGFloat = 0) -> NSStackView {
        let stack = Surface(views: items)
        stack.orientation = .vertical
        stack.alignment = .leading
        stack.distribution = .fill
        stack.edgeInsets = NSEdgeInsets(top: margin, left: margin, bottom: margin, right: margin)
        stack.spacing = 10
        for view in items { view.widthAnchor.constraint(equalTo: stack.widthAnchor, constant: -2 * margin).isActive = true }
        return stack
    }

    private func list(_ table: NSTableView, title: String, height: CGFloat) -> NSScrollView {
        table.headerView = nil
        let column = NSTableColumn(identifier: NSUserInterfaceItemIdentifier(title))
        column.resizingMask = .autoresizingMask
        table.addTableColumn(column)
        table.columnAutoresizingStyle = .uniformColumnAutoresizingStyle
        table.rowHeight = height
        table.usesAlternatingRowBackgroundColors = true
        table.setAccessibilityLabel(title)
        table.dataSource = self
        table.delegate = self
        let scroll = NSScrollView()
        scroll.hasVerticalScroller = true
        scroll.autohidesScrollers = true
        scroll.borderType = .bezelBorder
        scroll.documentView = table
        return scroll
    }

    @objc private func refresh() {
        let old = record?.run.id
        let query = search.stringValue.trimmingCharacters(in: .whitespacesAndNewlines)
        matches = catalog.records.filter {
            $0.matches(query, range: period.indexOfSelectedItem, filter: filter.indexOfSelectedItem)
        }
        count.stringValue = "\(matches.count) of \(catalog.records.count)" +
            (catalog.rejected == 0 ? "" : "  ·  \(catalog.rejected) unreadable")
        count.textColor = catalog.rejected == 0 ? .secondaryLabelColor : .systemOrange
        updating = true
        workTable.deselectAll(nil)
        workTable.reloadData()
        if !matches.isEmpty {
            let index = matches.firstIndex { $0.run.id == old } ?? 0
            workTable.selectRowIndexes(IndexSet(integer: index), byExtendingSelection: false)
            workTable.scrollRowToVisible(index)
        }
        updating = false
        selectWork()
    }

    private func selectWork() {
        updating = true
        repoTable.deselectAll(nil)
        repoTable.reloadData()
        if let record {
            let run = record.run
            title.stringValue = run.name
            caption.stringValue = "\(record.active ? "Active" : "Archived")   ·   \(record.result)   ·   \(run.successes.count) of \(run.targets.count) recorded   ·   \(run.id.uuidString)"
            caption.toolTip = caption.stringValue
            let index = run.targets.firstIndex { $0.status == .uncertain || $0.status == .failed } ?? 0
            repoTable.selectRowIndexes(IndexSet(integer: index), byExtendingSelection: false)
            repoTable.scrollRowToVisible(index)
        } else {
            title.stringValue = catalog.records.isEmpty ? "No work recorded yet" : "No matches"
            caption.stringValue = catalog.records.isEmpty ? "Prepare a Work Commit to start recording activity." : "Try another date or search."
        }
        updating = false
        selectTarget()
    }

    private func selectTarget() {
        sha.stringValue = target?.receipt.map { "Recorded SHA   " + $0.commit } ?? "No confirmed commit for this target"
        if let target {
            if target.status == .uncertain {
                message("Uncertain outcome. Check the active receipt or inspect Git manually. Do not retry.", warning: true)
            } else if target.status == .succeeded {
                message("Recorded success. Verify the receipt and actual commit before opening.")
            } else {
                message(target.detail.isEmpty ? "No commit recorded for this target." : target.detail, warning: target.status == .failed)
            }
        } else {
            message(catalog.rejected > 0 ? "Unreadable records were skipped and left untouched." : "Select work to see its local record.")
        }
        setBusy(false)
        showEvents()
    }

    func message(_ value: String, warning: Bool = false) {
        notice.stringValue = value
        notice.toolTip = value
        notice.textColor = warning ? .systemOrange : .secondaryLabelColor
    }

    func setBusy(_ value: Bool) {
        busy = value
        for control in [workTable, repoTable, search, filter, period] { control.isEnabled = !busy }
        let eligible = target?.status == .succeeded && target?.receipt != nil
        inspect.isEnabled = !busy && eligible
        open.isEnabled = !busy && eligible
        resume.isEnabled = !busy && record?.active == true && record?.run.id == activeID
        linked.isEnabled = !busy && record.map { linkIDs.contains($0.run.id) } == true
    }

    @objc private func showEvents() {
        guard let record else { text.string = ""; return }
        let rows = record.events.filter { oneRepo.state != .on || $0.index == repoTable.selectedRow }
        let commands = section.selectedSegment == 1
        commandFilter.isHidden = !commands
        oneRepo.isHidden = section.selectedSegment == 2
        let query = commandFilter.stringValue.trimmingCharacters(in: .whitespacesAndNewlines)
        if section.selectedSegment == 2 {
            text.string = target.map { item in
                (["Recorded message", item.message, "", "Selected staged versions"] + item.paths.map { $0.debugDescription }).joined(separator: "\n")
            } ?? ""
        } else {
            var lines = [String]()
            for event in rows {
                let stamp = clock.string(from: Date(timeIntervalSince1970: event.time))
                let source = event.index.flatMap { record.run.targets.indices.contains($0) ? record.run.targets[$0].location.folder : nil }
                let label = [stamp, source, event.kind.title].compactMap { $0 }.joined(separator: "   ·   ")
                if commands {
                    let hits = event.commands.filter { query.isEmpty || $0.command.localizedCaseInsensitiveContains(query) }
                    guard !hits.isEmpty else { continue }
                    lines.append(label)
                    for command in hits {
                        let exit = command.exitCode.map(String.init) ?? "?"
                        lines.append("  \(command.command.padding(toLength: 27, withPad: " ", startingAt: 0))  exit \(exit)   \(command.elapsedMs) ms")
                    }
                } else {
                    lines.append(label)
                    if !event.detail.isEmpty { lines.append("  " + event.detail) }
                }
                lines.append("")
            }
            let empty = commands ? "No recorded command results for this selection." : "No event timestamps were recorded for this selection."
            text.string = lines.isEmpty ? empty : lines.joined(separator: "\n")
        }
        text.scrollToBeginningOfDocument(nil)
    }

    func tableViewSelectionDidChange(_ notification: Notification) {
        guard !updating else { return }
        if notification.object as? NSTableView === workTable { selectWork() }
        else { selectTarget() }
    }

    func numberOfRows(in tableView: NSTableView) -> Int {
        tableView === workTable ? matches.count : record?.run.targets.count ?? 0
    }

    func tableView(_ tableView: NSTableView, viewFor column: NSTableColumn?, row: Int) -> NSView? {
        if tableView === workTable {
            let item = matches[row]
            let title = label(item.run.name, size: 14, weight: .semibold)
            let status = label("\(item.active ? "Active" : "Archived")  ·  \(item.result)  ·  \(item.run.successes.count)/\(item.run.targets.count)")
            status.textColor = item.needsAttention ? .systemOrange : .secondaryLabelColor
            let date = label(item.lastDate.map { clock.string(from: $0) } ?? "No recorded date", size: 12, color: .secondaryLabelColor)
            let cell = NSStackView(views: [title, status, date])
            cell.orientation = .vertical
            cell.alignment = .leading
            cell.distribution = .fill
            for field in [title, status, date] {
                field.widthAnchor.constraint(equalTo: cell.widthAnchor, constant: -20).isActive = true
            }
            cell.spacing = 2
            cell.edgeInsets = NSEdgeInsets(top: 8, left: 10, bottom: 6, right: 10)
            return cell
        }
        guard let item = record?.run.targets[row] else { return nil }
        let title = label(item.location.title, weight: .semibold)
        title.setContentHuggingPriority(.defaultLow, for: .horizontal)
        let status = label(item.status == .succeeded ? "Recorded success" : item.status.rawValue.capitalized,
                           weight: .medium, color: [.failed, .uncertain].contains(item.status) ? .systemOrange : .secondaryLabelColor)
        let id = label(item.receipt.map { String($0.commit.prefix(12)) } ?? "—")
        id.font = .monospacedSystemFont(ofSize: 12, weight: .regular)
        let cell = line([title, status, id])
        cell.edgeInsets = NSEdgeInsets(top: 0, left: 10, bottom: 0, right: 10)
        cell.toolTip = item.location.path
        return cell
    }
}
