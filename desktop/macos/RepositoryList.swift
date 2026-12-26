import AppKit

private final class RepositoryTable: NSTableView {
    var openSelection: (() -> Void)?

    override func keyDown(with event: NSEvent) {
        guard selectedRow >= 0,
              let cell = view(atColumn: 0, row: selectedRow, makeIfNecessary: true) as? NSStackView else {
            super.keyDown(with: event)
            return
        }
        if event.keyCode == 36 || event.keyCode == 76 {
            openSelection?()
        } else if event.charactersIgnoringModifiers == " " {
            (cell.arrangedSubviews.first as? NSButton)?.performClick(nil)
        } else if let button = cell.arrangedSubviews.dropFirst().first as? NSButton,
                  (event.specialKey == .leftArrow && button.state == .on) ||
                  (event.specialKey == .rightArrow && button.state == .off) {
            button.performClick(nil)
        } else {
            super.keyDown(with: event)
        }
    }
}

@MainActor
final class RepositoryList: NSObject, NSTableViewDataSource, NSTableViewDelegate, NSSearchFieldDelegate {
    let view: NSView
    let table: NSTableView
    let search = NSSearchField()
    private(set) var visible = [RepoEntry]()
    var onOpen: ((RepoEntry) -> Void)?
    var onToggle: ((RepoEntry) -> Void)?
    var onSelection: (() -> Void)?
    var selected: RepoEntry? {
        visible.indices.contains(table.selectedRow) ? visible[table.selectedRow] : nil
    }

    // Two directories can share names and branch labels. Only the verified
    // common Git identity can place a linked checkout under a parent.
    private struct Family: Hashable {
        let id: String
        let instance: String?

        init(_ entry: RepoEntry) {
            id = entry.location.family
            instance = entry.location.instance
        }
    }

    private var entries = [RepoEntry]()
    private var children = [Family: [RepoEntry]]()
    private var expanded = Set<Family>()
    private var checked = Set<Data>()
    private var updating = false
    private var query: String { search.stringValue.trimmingCharacters(in: .whitespacesAndNewlines) }

    override init() {
        let stack = NSStackView()
        let list = RepositoryTable()
        view = stack
        table = list
        super.init()

        search.placeholderString = "Find a repository, branch or path"
        search.setAccessibilityLabel("Search all repositories and worktrees")
        search.sendsSearchStringImmediately = true
        search.delegate = self
        search.target = self
        search.action = #selector(refresh)
        search.setContentHuggingPriority(.defaultLow, for: .horizontal)

        list.openSelection = { [weak self] in self?.openSelected() }
        list.target = self
        list.doubleAction = #selector(openSelected)
        list.headerView = nil
        list.rowHeight = 50
        list.usesAlternatingRowBackgroundColors = true
        list.setAccessibilityLabel("Main and linked worktrees")
        list.setAccessibilityHelp("Press Space to select a worktree or Return to open its log.")
        let column = NSTableColumn(identifier: NSUserInterfaceItemIdentifier("Repository"))
        column.resizingMask = .autoresizingMask
        list.addTableColumn(column)
        list.columnAutoresizingStyle = .uniformColumnAutoresizingStyle
        list.delegate = self
        list.dataSource = self

        let scroll = NSScrollView()
        scroll.hasVerticalScroller = true
        scroll.autohidesScrollers = true
        scroll.borderType = .bezelBorder
        scroll.documentView = list
        scroll.setContentHuggingPriority(.defaultLow, for: .vertical)
        stack.orientation = .vertical
        stack.alignment = .leading
        stack.distribution = .fill
        stack.spacing = 8
        for item in [search, scroll] {
            stack.addArrangedSubview(item)
            item.widthAnchor.constraint(equalTo: stack.widthAnchor).isActive = true
        }
    }

    func display(_ entries: [RepoEntry], checked: [String], reveal: String? = nil) {
        self.entries = entries
        self.checked = Set(checked.map { Data($0.utf8) })
        children = Dictionary(grouping: entries.filter { !$0.main }, by: Family.init)
        if let reveal, let entry = entries.first(where: { $0.location.path.utf8.elementsEqual(reveal.utf8) }) {
            if !entry.main { expanded.insert(Family(entry)) }
            if !matches(entry, query) { search.stringValue = "" }
            reload(selecting: reveal)
        } else {
            refresh()
        }
    }

    private func matches(_ entry: RepoEntry, _ filter: String) -> Bool {
        let place = entry.location
        return filter.isEmpty || [place.folder, place.name, place.branch, place.path].contains {
            $0.localizedCaseInsensitiveContains(filter)
        }
    }

    @objc func refresh() {
        reload(selecting: selected?.location.path)
    }

    private func reload(selecting path: String?) {
        // Searching includes folded children without changing the user's
        // disclosure choices. A missing parent cannot hide a saved shortcut.
        updating = true
        let filter = query
        let parents = Set(entries.filter(\.main).map(Family.init))
        visible.removeAll(keepingCapacity: true)
        for entry in entries {
            let family = Family(entry)
            if !entry.main && parents.contains(family) { continue }
            if matches(entry, filter) { visible.append(entry) }
            if entry.main && (!filter.isEmpty || expanded.contains(family)) {
                visible.append(contentsOf: (children[family] ?? []).filter { matches($0, filter) })
            }
        }
        table.deselectAll(nil)
        table.reloadData()
        if !visible.isEmpty {
            let row = path.flatMap { path in
                visible.firstIndex { $0.location.path.utf8.elementsEqual(path.utf8) }
            } ?? 0
            table.selectRowIndexes(IndexSet(integer: row), byExtendingSelection: false)
            table.scrollRowToVisible(row)
        }
        updating = false
        onSelection?()
    }

    func control(_ control: NSControl, textView: NSTextView, doCommandBy command: Selector) -> Bool {
        guard selected != nil, command == #selector(NSResponder.moveDown(_:)) else { return false }
        return table.window?.makeFirstResponder(table) == true
    }

    func tableViewSelectionDidChange(_ notification: Notification) {
        if !updating { onSelection?() }
    }

    @objc private func openSelected() {
        if let selected { onOpen?(selected) }
    }

    @objc private func toggle(_ sender: NSButton) {
        guard visible.indices.contains(sender.tag) else { return }
        let entry = visible[sender.tag]
        table.selectRowIndexes(IndexSet(integer: sender.tag), byExtendingSelection: false)
        onToggle?(entry)
    }

    @objc private func disclose(_ sender: NSButton) {
        guard visible.indices.contains(sender.tag) else { return }
        let entry = visible[sender.tag]
        let family = Family(entry)
        if !expanded.insert(family).inserted { expanded.remove(family) }
        reload(selecting: entry.location.path)
    }

    func numberOfRows(in tableView: NSTableView) -> Int { visible.count }

    func tableView(_ tableView: NSTableView, viewFor column: NSTableColumn?, row: Int) -> NSView? {
        let entry = visible[row]
        let place = entry.location
        let family = Family(entry)
        let kind = entry.main ? "Main Worktree" : "Linked Worktree"
        let box = NSButton(checkboxWithTitle: "", target: self, action: #selector(toggle(_:)))
        box.state = checked.contains(Data(place.path.utf8)) ? .on : .off
        box.tag = row
        box.setAccessibilityLabel("\(kind), \(place.folder), \(place.branch), \(place.path)")
        let cell = NSStackView(views: [box])
        cell.distribution = .fill
        cell.spacing = 6
        cell.edgeInsets = NSEdgeInsets(top: 0, left: entry.main ? 8 : 54, bottom: 0, right: 10)

        if entry.main {
            let handle: NSView
            if query.isEmpty, let linked = children[family], !linked.isEmpty {
                let button = NSButton(title: "", target: self, action: #selector(disclose(_:)))
                button.bezelStyle = .disclosure
                button.setButtonType(.pushOnPushOff)
                button.state = expanded.contains(family) ? .on : .off
                button.tag = row
                button.setAccessibilityLabel("Show or hide \(linked.count) linked worktrees for \(place.folder)")
                handle = button
            } else {
                handle = NSView()
            }
            handle.widthAnchor.constraint(equalToConstant: 16).isActive = true
            cell.addArrangedSubview(handle)
        }

        let title = label(place.folder, size: 14, weight: entry.main ? .semibold : .medium)
        let branch = label(place.branch, weight: .medium, color: .systemBlue)
        let badge = label(entry.available ? kind : "Unavailable", size: 12, weight: .medium,
                          color: entry.available ? .secondaryLabelColor : .systemRed)
        badge.setContentCompressionResistancePriority(.required, for: .horizontal)
        branch.setContentHuggingPriority(.defaultLow, for: .horizontal)
        let heading = NSStackView(views: [title, branch, badge])
        heading.spacing = 12
        heading.distribution = .fill
        let path = label(place.path, size: 12, color: .secondaryLabelColor)
        path.lineBreakMode = .byTruncatingHead
        let details = NSStackView(views: [heading, path])
        details.orientation = .vertical
        details.alignment = .leading
        details.spacing = 3
        heading.widthAnchor.constraint(equalTo: details.widthAnchor).isActive = true
        path.widthAnchor.constraint(equalTo: details.widthAnchor).isActive = true
        cell.addArrangedSubview(details)
        cell.toolTip = "\(kind)  ·  \(place.branch)\n\(place.path)"
        return cell
    }
}
