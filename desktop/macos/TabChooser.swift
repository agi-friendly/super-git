import AppKit

private final class TabChoicesTable: NSTableView {
    var activate: () -> Void = {}
    var dismiss: () -> Void = {}

    override func keyDown(with event: NSEvent) {
        switch event.keyCode {
        case 36, 76: activate()
        case 53: dismiss()
        default: super.keyDown(with: event)
        }
    }
}

private final class TabChoiceCell: NSTableCellView {
    let folder = label("", size: 14, weight: .semibold)
    let branch = label("", weight: .medium, color: .systemBlue)
    let path = label("", size: 12, color: .secondaryLabelColor)
    let state = label("", size: 12, weight: .medium)

    override init(frame frameRect: NSRect) {
        super.init(frame: frameRect)
        for field in [folder, branch, path, state] { addSubview(field) }
        textField = folder
        path.lineBreakMode = .byTruncatingHead
        state.alignment = .right
    }

    required init?(coder: NSCoder) { fatalError("Programmatic cell") }

    override var isFlipped: Bool { true }

    override func layout() {
        super.layout()
        // Keep long names and branch labels clear of the tab status.
        let width = max(0, bounds.width - 20)
        let textWidth = max(0, width - 150)
        folder.frame = NSRect(x: 10, y: 3, width: textWidth, height: 19)
        branch.frame = NSRect(x: 10, y: 22, width: textWidth, height: 18)
        path.frame = NSRect(x: 10, y: 40, width: width, height: 17)
        state.frame = NSRect(x: 10 + textWidth, y: 4, width: 150, height: 18)
    }
}

@MainActor
final class TabChooser: NSObject, NSTableViewDelegate, NSTableViewDataSource, NSSearchFieldDelegate {
    let view: NSView
    let search = NSSearchField()
    let table: NSTableView
    let open = NSButton(title: "Open Tab", target: nil, action: nil)
    let manager = NSButton(title: "Repo Manager…", target: nil, action: nil)
    let cancel = NSButton(title: "Cancel", target: nil, action: nil)
    private(set) var rows = [RepoEntry]()
    private let entries: [RepoEntry]
    private let tabs: [String]
    private let viewing: String?
    private let catalog: RepoManagerState
    private let onOpen: (String) -> Void
    private let onManager: () -> Void
    private let onCancel: () -> Void
    var status: NSTextField { hint }
    private let hint = label("", size: 12, color: .secondaryLabelColor)
    private let empty = label("", size: 14, weight: .medium, color: .secondaryLabelColor)

    private var full: Bool { tabs.count >= RepoManagerState.limit }
    private var selected: RepoEntry? {
        rows.indices.contains(table.selectedRow) ? rows[table.selectedRow] : nil
    }

    init(entries: [RepoEntry], tabs: [String], viewing: String? = nil, manager layout: RepoManagerState = RepoManagerState(),
         onOpen: @escaping (String) -> Void,
         onManager: @escaping () -> Void, onCancel: @escaping () -> Void) {
        self.entries = entries
        self.tabs = tabs
        self.viewing = viewing
        var catalog = layout
        catalog.entries = entries
        self.catalog = catalog
        self.onOpen = onOpen
        self.onManager = onManager
        self.onCancel = onCancel
        let content = Surface()
        let list = TabChoicesTable()
        view = content
        table = list
        super.init()

        search.placeholderString = "Search folder, alias, branch or path"
        search.setAccessibilityLabel("Search registered checkouts")
        search.sendsSearchStringImmediately = true
        search.delegate = self
        search.target = self
        search.action = #selector(refresh)
        list.activate = { [weak self] in self?.openSelected() }
        list.dismiss = { [weak self] in self?.dismiss() }
        list.target = self
        list.doubleAction = #selector(doubleClick)
        list.headerView = nil
        list.style = .plain
        list.rowHeight = 60
        list.intercellSpacing = .zero
        list.usesAlternatingRowBackgroundColors = true
        list.setAccessibilityLabel("Registered worktrees")
        list.setAccessibilityHelp("Use the arrow keys to choose a checkout and Return to open its log.")
        let column = NSTableColumn(identifier: NSUserInterfaceItemIdentifier("Checkout"))
        column.resizingMask = .autoresizingMask
        list.addTableColumn(column)
        list.columnAutoresizingStyle = .uniformColumnAutoresizingStyle
        list.dataSource = self
        list.delegate = self
        let scroll = NSScrollView()
        scroll.documentView = list
        scroll.hasVerticalScroller = true
        scroll.autohidesScrollers = true
        scroll.borderType = .bezelBorder
        let body = NSView()
        for item in [scroll, empty] as [NSView] {
            body.addSubview(item)
            item.translatesAutoresizingMaskIntoConstraints = false
        }
        NSLayoutConstraint.activate([
            scroll.topAnchor.constraint(equalTo: body.topAnchor),
            scroll.bottomAnchor.constraint(equalTo: body.bottomAnchor),
            scroll.leadingAnchor.constraint(equalTo: body.leadingAnchor),
            scroll.trailingAnchor.constraint(equalTo: body.trailingAnchor),
            empty.centerXAnchor.constraint(equalTo: body.centerXAnchor),
            empty.centerYAnchor.constraint(equalTo: body.centerYAnchor),
        ])

        let title = label("Open a worktree", size: 16, weight: .semibold)
        title.setContentHuggingPriority(.defaultLow, for: .horizontal)
        let count = label("\(tabs.count) of \(RepoManagerState.limit) tabs open", size: 12,
                          color: full ? .systemOrange : .secondaryLabelColor)
        let header = NSStackView(views: [title, count])
        header.distribution = .fill
        open.target = self
        open.action = #selector(openSelected)
        open.bezelColor = .systemBlue
        manager.target = self
        manager.action = #selector(showManager)
        cancel.target = self
        cancel.action = #selector(dismiss)
        cancel.keyEquivalent = "\u{1b}"
        let footer = NSStackView(views: [manager, NSView(), cancel, open])
        footer.distribution = .fill
        content.orientation = .vertical
        content.distribution = .fill
        content.alignment = .leading
        content.spacing = 10
        content.edgeInsets = NSEdgeInsets(top: 14, left: 14, bottom: 14, right: 14)
        for item in [header, search, body, hint, footer] {
            content.addArrangedSubview(item)
            item.widthAnchor.constraint(equalTo: content.widthAnchor, constant: -28).isActive = true
        }
        content.setFrameSize(NSSize(width: 560, height: 400))
        refresh()
    }

    @objc func refresh() {
        let previous = selected?.location.path
        let query = search.stringValue.trimmingCharacters(in: .whitespacesAndNewlines)
        // Search accepts composed and decomposed spelling. Navigation below
        // always uses the original checkout path, never a display label.
        rows = entries.filter { entry in
            let place = entry.location
            // An alias is shared by the family. Without one, keep the
            // chooser scoped to the visible folder, branch and path.
            if let alias = catalog.alias(for: place),
               alias.localizedCaseInsensitiveContains(query) || place.name.localizedCaseInsensitiveContains(query) {
                return true
            }
            return query.isEmpty || [place.folder, place.branch, place.path].contains {
                $0.localizedCaseInsensitiveContains(query)
            }
        }
        table.deselectAll(nil)
        table.reloadData()
        empty.isHidden = !rows.isEmpty
        empty.stringValue = entries.isEmpty ? "No registered worktrees yet" : "No matching worktrees"
        if !rows.isEmpty {
            let index = previous.flatMap { path in
                rows.firstIndex { $0.location.path.utf8.elementsEqual(path.utf8) }
            } ?? 0
            select(index)
        }
        updateActions()
    }

    private func select(_ index: Int) {
        table.selectRowIndexes(IndexSet(integer: index), byExtendingSelection: false)
        table.scrollRowToVisible(index)
    }

    private func updateActions() {
        let existing = selected.map { tabs.containsPath($0.location.path) } ?? false
        open.title = existing ? "Switch to Tab" : "Open Tab"
        open.isEnabled = selected?.available == true && (existing || !full)
        if entries.isEmpty {
            hint.stringValue = "Use Repo Manager to register a folder."
        } else if rows.isEmpty {
            hint.stringValue = "Try another search or clear the field."
        } else if selected?.available == false {
            hint.stringValue = "Folder missing or unverified. Check it in Repo Manager."
        } else if full {
            hint.stringValue = "Tab limit reached. Switch to an open tab or close one first."
        } else {
            hint.stringValue = "↑ ↓  Choose      ↩  Open      Esc  Cancel     ·     Your work target stays pinned."
        }
    }

    private var composing: Bool { (search.currentEditor() as? NSTextView)?.hasMarkedText() == true }

    @objc private func openSelected() {
        guard !composing, open.isEnabled, let entry = selected, entry.available else { return }
        onOpen(entry.location.path)
    }

    @objc private func doubleClick() {
        if table.clickedRow >= 0 && table.clickedRow == table.selectedRow { openSelected() }
    }

    @objc private func showManager() { onManager() }
    @objc private func dismiss() { if !composing { onCancel() } }

    func control(_ control: NSControl, textView: NSTextView, doCommandBy command: Selector) -> Bool {
        guard !textView.hasMarkedText() else { return false }
        switch command {
        case #selector(NSResponder.moveDown(_:)), #selector(NSResponder.moveUp(_:)):
            guard !rows.isEmpty else { return true }
            let step = command == #selector(NSResponder.moveDown(_:)) ? 1 : -1
            select(max(0, min(rows.count - 1, table.selectedRow + step)))
        case #selector(NSResponder.insertNewline(_:)): openSelected()
        case #selector(NSResponder.cancelOperation(_:)): dismiss()
        default: return false
        }
        return true
    }

    func numberOfRows(in tableView: NSTableView) -> Int { rows.count }
    func tableViewSelectionDidChange(_ notification: Notification) { updateActions() }

    func tableView(_ tableView: NSTableView, viewFor column: NSTableColumn?, row: Int) -> NSView? {
        let entry = rows[row]
        let place = entry.location
        let cell = TabChoiceCell(frame: .zero)
        cell.folder.stringValue = catalog.displayFolder(for: place)
        cell.branch.stringValue = place.branch
        cell.path.stringValue = place.path
        var tags = [String]()
        if let tab = tabs.indexOfPath(place.path) {
            let current = viewing?.utf8.elementsEqual(place.path.utf8) == true
            tags.append(current ? "Current" : "Tab \(tab + 1)")
        }
        if !entry.available {
            tags.append("Unavailable")
            cell.state.textColor = .systemRed
        } else if tags.isEmpty {
            tags.append(full ? "Tab limit" : (entry.main ? "Main" : "Linked"))
            cell.state.textColor = .secondaryLabelColor
        }
        cell.state.stringValue = tags.joined(separator: "  ·  ")
        cell.toolTip = catalog.title(for: place) + "\n" + place.path
        cell.setAccessibilityElement(true)
        cell.setAccessibilityRole(.staticText)
        cell.setAccessibilityLabel([cell.folder.stringValue, place.branch, place.path, cell.state.stringValue].joined(separator: ", "))
        return cell
    }
}
