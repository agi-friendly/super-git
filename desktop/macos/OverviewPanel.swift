import AppKit

@MainActor
final class OverviewPanel: NSObject, NSTableViewDataSource, NSTableViewDelegate {
    let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 1160, height: 748),
                          styleMask: [.titled, .resizable], backing: .buffered, defer: false)
    let worktrees = SpaceRows()
    let table = CommitList()
    let cues = CueBoard()
    var cueSettings = CueSettings()
    let fetch = NSButton(title: "Review Fetch…", target: nil, action: nil)
    var reviewAfterRefresh = false
    private var journal: FetchJournal?
    let refresh = NSButton(title: "Refresh Local", target: nil, action: nil)
    let open = NSButton(title: "Open Log", target: nil, action: nil)
    let close = NSButton(title: "Close", target: nil, action: nil)
    let inspect = NSButton(title: "Inspect Change…", target: nil, action: nil)
    let save = NSButton(title: "Save Watch", target: nil, action: nil)
    let reset = NSButton(title: "Clear Filters", target: nil, action: nil)
    let feed = NSSegmentedControl(labels: ["Upstream only", "Recent HEAD"], trackingMode: .selectOne, target: nil, action: nil)
    let scope = NSSegmentedControl(labels: ["All tabs", "Selected"], trackingMode: .selectOne, target: nil, action: nil)
    let noKey = NSButton(checkboxWithTitle: "No issue key", target: nil, action: nil)
    let search = NSSearchField()
    let author = NSSearchField()
    let summary = label("", weight: .medium)
    let notice = label("", weight: .medium)
    let count = label("", size: 12, color: .secondaryLabelColor)
    private let focus = label("", weight: .medium)
    private let clock = label("", size: 12, color: .secondaryLabelColor)
    private(set) var rows: [SpaceRow]
    private(set) var selected: Int
    private(set) var matches = [SpaceChange]()
    private var saved: SpaceWatch
    var saveWatch: (SpaceWatch) throws -> Void = { _ in }
    var reading = false { didSet { controls() } }
    private var scanning = false
    private var restoreChange: (index: Int, sha: String)?

    var watch: SpaceWatch { SpaceWatch(search: search.stringValue, authors: author.stringValue, noKey: noKey.state == .on) }
    var change: SpaceChange? { matches.indices.contains(table.selectedRow) ? matches[table.selectedRow] : nil }

    init(rows: [SpaceRow], watch: SpaceWatch) {
        self.rows = rows
        selected = rows.firstIndex(where: { $0.viewed }) ?? 0
        saved = watch
        super.init()
        window.title = "Space Overview"
        window.isReleasedWhenClosed = false
        window.isRestorable = false
        window.contentMinSize = NSSize(width: 1080, height: 620)
        worktrees.onSelect = { [weak self] row in
            self?.restoreChange = nil
            self?.selected = row
            self?.showRow()
            self?.filter()
        }
        close.keyEquivalent = "\u{1b}"
        refresh.keyEquivalent = "r"
        refresh.keyEquivalentModifierMask = [.command]
        refresh.toolTip = "Read local refs, worktrees and commits again. No fetch."
        fetch.toolTip = "Review upstreams for Open Tabs offline. Log selection and filters have no effect."
        open.toolTip = "Open this worktree’s HEAD log and keep the work target"
        notice.isSelectable = true
        summary.setContentHuggingPriority(.defaultLow, for: .horizontal)
        notice.setContentHuggingPriority(.defaultLow, for: .horizontal)
        count.setContentHuggingPriority(.defaultLow, for: .horizontal)
        let header = line([label("Space Overview", size: 21, weight: .semibold), NSView(), clock, refresh, fetch, close])
        let help = label("Local refs only   ·   Server state unknown   ·   Ref times show local movements, not fetches",
                         size: 12, color: .secondaryLabelColor)
        let bar = line([summary, help])
        let selection = line([notice, NSView(), open])
        worktrees.view.heightAnchor.constraint(equalToConstant: 248).isActive = true
        configureFilters(watch)
        let mode = line([label("Changes", size: 17, weight: .semibold), feed, scope, cues.configure, NSView(), count])
        let filters = line([search, author, noKey, reset, save])
        let scroll = changesList()
        let hint = label("One row per worktree and commit   ·   Double-click for details",
                         size: 12, color: .secondaryLabelColor)
        let footer = line([hint, NSView(), focus, inspect])
        let parts: [NSView] = [header, bar, worktrees.view, selection, mode, filters, cues.strip, scroll, footer]
        let stack = Surface(views: parts)
        stack.orientation = .vertical
        stack.alignment = .leading
        stack.spacing = 10
        stack.edgeInsets = NSEdgeInsets(top: 16, left: 18, bottom: 14, right: 18)
        stack.detachesHiddenViews = true
        for part in parts { part.widthAnchor.constraint(equalTo: stack.widthAnchor, constant: -36).isActive = true }
        window.contentView = stack
        window.initialFirstResponder = worktrees.table
    }

    private func line(_ views: [NSView]) -> NSStackView {
        let line = NSStackView(views: views)
        line.spacing = 12
        line.alignment = .centerY
        line.detachesHiddenViews = false
        return line
    }

    private func configureFilters(_ watch: SpaceWatch) {
        feed.setAccessibilityLabel("Commit range")
        feed.setToolTip("Locally known upstream commits not in this worktree’s HEAD", forSegment: 0)
        feed.setToolTip("Current local HEAD and its ancestors", forSegment: 1)
        scope.setAccessibilityLabel("Worktree scope")
        for control in [feed, scope] { control.selectedSegment = 0 }
        search.placeholderString = "Filter subject, author, SHA or worktree"
        search.setAccessibilityLabel("Filter changes")
        search.setContentHuggingPriority(.defaultLow, for: .horizontal)
        author.placeholderString = "Authors, separated by commas"
        author.setAccessibilityLabel("Match any author name")
        author.widthAnchor.constraint(equalToConstant: 260).isActive = true
        for field in [search, author] { field.sendsSearchStringImmediately = true }
        noKey.toolTip = "Subjects without an issue pattern like ABC-123 or #123"
        save.toolTip = "Remember these filters on this Mac. Clear and save to forget them."
        for control: NSControl in [feed, scope, search, author, noKey] {
            control.target = self
            control.action = #selector(filter)
        }
        save.target = self
        save.action = #selector(remember)
        reset.target = self
        reset.action = #selector(clear)
        search.stringValue = watch.search
        author.stringValue = watch.authors
        noKey.state = watch.noKey ? .on : .off
    }

    private func changesList() -> NSScrollView {
        table.setAccessibilityLabel("Matching changes in the loaded local history")
        table.usesAlternatingRowBackgroundColors = true
        table.intercellSpacing = NSSize(width: 10, height: 0)
        table.rowHeight = 30
        table.allowsColumnReordering = false
        let columns = [("Worktree", 145), ("Subject", 450), ("Author", 148), ("Commit date", 114), ("Commit", 108)]
        for (title, width) in columns {
            let column = NSTableColumn(identifier: NSUserInterfaceItemIdentifier(title))
            column.title = title
            column.width = CGFloat(width)
            column.minWidth = title == "Subject" ? 200 : CGFloat(width)
            column.resizingMask = title == "Subject" ? .autoresizingMask : []
            table.addTableColumn(column)
        }
        cues.install(in: table, after: 1)
        table.dataSource = self
        table.delegate = self
        let scroll = NSScrollView()
        scroll.documentView = table
        scroll.hasVerticalScroller = true
        scroll.autohidesScrollers = true
        scroll.borderType = .bezelBorder
        scroll.setContentHuggingPriority(.defaultLow, for: .vertical)
        return scroll
    }

    func display(_ rows: [SpaceRow], complete: Bool) {
        if !complete && !scanning {
            restoreChange = changeID
            cues.invalidate()
        }
        self.rows = rows
        scanning = !complete
        let snapshots = rows.compactMap(\.snapshot)
        let dirty = snapshots.filter { $0.dirty == true }.count
        let unknown = rows.count - snapshots.filter { $0.dirty != nil }.count
        let behind = snapshots.filter { ($0.behind ?? 0) > 0 }.count
        let valid = snapshots.filter { $0.behind != nil }.count
        if complete {
            journal = try? FetchJournal.load()
            clock.stringValue = "Local scan finished  " + Date().formatted(date: .abbreviated, time: .standard)
            var parts = ["\(rows.count) worktrees", "\(dirty) dirty"]
            if unknown > 0 { parts.append("\(unknown) status unknown") }
            parts += ["\(valid) compared", "\(behind) behind"]
            summary.stringValue = parts.joined(separator: "   ·   ")
        } else {
            let checked = rows.filter { $0.snapshot != nil || $0.error != nil }.count
            clock.stringValue = "Reading locally…  \(checked) of \(rows.count)"
            summary.stringValue = reviewAfterRefresh
                ? "Preparing Fetch review for Open Tabs offline…"
                : "\(rows.count) worktrees   ·   Checking local refs and files…"
        }
        worktrees.display(rows, selecting: selected)
        showRow()
        filter()
    }

    func showRow() {
        let row = rows[selected]
        open.toolTip = "Open " + row.path + " without changing the work target"
        let warning = row.error != nil || row.snapshot?.comparisonError != nil || row.snapshot?.statusError != nil
        let last = row.snapshot.flatMap(FetchTarget.init).flatMap { journal?.description(for: $0) }
        let suffix = last.map { "    ·    Last fetch attempt   " + $0 } ?? ""
        message("\(selected + 1)   " + row.folder + "    ·    " + row.note + suffix, warning: warning)
        notice.toolTip = row.path + "\n" + row.note + suffix
    }

    func message(_ text: String, warning: Bool = false) {
        notice.stringValue = text
        notice.toolTip = text
        notice.textColor = warning ? .systemRed : .labelColor
    }

    @objc private func remember() {
        do {
            try saveWatch(watch)
            saved = watch
            message(saved == SpaceWatch() ? "Saved watch removed." : "Watch saved on this Mac.")
            controls()
        } catch { message("Could not save watch. " + error.localizedDescription, warning: true) }
    }

    @objc private func clear() {
        search.stringValue = ""
        author.stringValue = ""
        noKey.state = .off
        showRow()
        filter()
    }

    @objc private func filter() {
        // Never let process completion order choose the selected change.
        // Preserve a selection by checkout and full ID across a local refresh.
        if scanning {
            matches.removeAll()
            table.deselectAll(nil)
            table.reloadData()
            count.stringValue = "Reading locally…"
            controls()
            return
        }
        let incoming = feed.selectedSegment == 0
        let indices = scope.selectedSegment == 0 ? Array(rows.indices) : [selected]
        var loaded = [SpaceChange]()
        var unavailable = 0
        var omitted = 0
        for i in indices {
            guard let snapshot = rows[i].snapshot,
                  incoming ? snapshot.behind != nil : snapshot.head == nil || !snapshot.recent.isEmpty else {
                unavailable += 1
                continue
            }
            let commits = incoming ? snapshot.incoming : snapshot.recent
            if incoming { omitted += max(0, (snapshot.behind ?? 0) - commits.count) }
            loaded += commits.map { SpaceChange(checkout: snapshot, commit: $0, incoming: incoming, index: i) }
        }
        let previous = restoreChange ?? changeID
        let criteria = watch
        matches = loaded.filter { criteria.matches($0) }.sorted {
            if $0.commit.timestamp == $1.commit.timestamp { return $0.index < $1.index }
            return $0.commit.timestamp > $1.commit.timestamp
        }
        table.deselectAll(nil)
        table.reloadData()
        showCues()
        let restored = matches.firstIndex { $0.index == previous?.index && $0.commit.sha == previous?.sha }
        if restoreChange != nil && restored == nil {
            message("The previous change is no longer in this list. Select a change to inspect.", warning: true)
        } else if !matches.isEmpty {
            let row = restored ?? 0
            table.selectRowIndexes(IndexSet(integer: row), byExtendingSelection: false)
            table.scrollRowToVisible(row)
        }
        restoreChange = nil
        var parts = ["\(matches.count) of \(loaded.count) loaded", "Limit 50 per tab"]
        if omitted > 0 { parts.append("\(omitted) outside limit") }
        if unavailable > 0 { parts.append("\(unavailable) unavailable") }
        if unavailable == indices.count { parts[0] = incoming ? "Comparison unavailable" : "History unavailable" }
        count.stringValue = parts.joined(separator: "   ·   ")
        controls()
    }

    func showCues() {
        cues.display(cueSettings.enabled ? matches.map(CueItem.init) : [], settings: cueSettings)
    }

    private var changeID: (index: Int, sha: String)? { change.map { ($0.index, $0.commit.sha) } }

    private func controls() {
        if let change {
            focus.stringValue = "\(change.index + 1)   \(change.checkout.location.folder)    ·    \(change.commit.sha.prefix(10))"
            focus.toolTip = change.checkout.path + "\n" + change.commit.sha
        } else {
            focus.stringValue = ""
            focus.toolTip = nil
        }
        cues.configure.isEnabled = !scanning && !reading
        cues.interactive = !scanning && !reading
        inspect.isEnabled = !scanning && !reading && change != nil
        open.isEnabled = !scanning && !reading && rows[selected].snapshot != nil
        fetch.isEnabled = !scanning && !reading
        refresh.isEnabled = !scanning && !reading
        save.isEnabled = saved != watch && !reading && !scanning
        reset.isEnabled = watch != SpaceWatch() && !reading && !scanning
        worktrees.table.isEnabled = !reading
        for control: NSControl in [table, search, author, noKey, scope, feed] { control.isEnabled = !reading && !scanning }
    }

    func numberOfRows(in tableView: NSTableView) -> Int { matches.count }

    func tableViewSelectionDidChange(_ notification: Notification) { controls() }

    func tableView(_ tableView: NSTableView, viewFor column: NSTableColumn?, row: Int) -> NSView? {
        if column?.title == "Cues" { return cues.cell(at: row) }
        let item = matches[row]
        let location = item.checkout.location
        let text: String
        switch column?.title {
        case "Worktree": text = "\(item.index + 1)   \(location.folder)"
        case "Subject": text = item.commit.subject
        case "Author": text = item.commit.author
        case "Commit date": text = item.commit.date
        default: text = String(item.commit.sha.prefix(10))
        }
        let cell = label(text, weight: column?.title == "Worktree" ? .medium : .regular)
        if column?.title == "Commit" { cell.font = .monospacedSystemFont(ofSize: 13, weight: .regular) }
        cell.toolTip = [location.title, location.path, item.commit.sha, item.commit.subject, item.commit.author].joined(separator: "\n")
        return cell
    }
}
