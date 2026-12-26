import AppKit

// The longest path or branch must never move the action and membership
// columns. The header and every row use the table's actual available width.
private struct RepositoryColumns {
    static let nameX: CGFloat = 108
    let spacesX: CGFloat
    let openX: CGFloat

    init(width: CGFloat) {
        openX = width - 68
        spacesX = openX - min(260, max(104, (width * 0.19).rounded())) - 10
    }
}

private final class RepositoryHeader: NSView {
    let title = label("Repository / Worktree", size: 12, weight: .semibold, color: .secondaryLabelColor)
    let spaces = label("Spaces", size: 12, weight: .semibold, color: .secondaryLabelColor)

    override func layout() {
        super.layout()
        let columns = RepositoryColumns(width: bounds.width)
        let x = RepositoryColumns.nameX
        title.frame = NSRect(x: x, y: 0, width: max(0, columns.spacesX - x - 8), height: bounds.height)
        spaces.frame = NSRect(x: columns.spacesX, y: 0, width: 90, height: bounds.height)
    }
}

private final class RepositoryCell: NSView {
    let check = NSButton(checkboxWithTitle: "", target: nil, action: nil)
    let star = NSButton(title: "", target: nil, action: nil)
    let disclosure = NSButton(title: "", target: nil, action: nil)
    let count = label("", size: 12, weight: .medium, color: .secondaryLabelColor)
    let name = label("", size: 14, weight: .semibold)
    let branch = label("", size: 13, weight: .medium, color: .systemBlue)
    let path = label("", size: 12, color: .secondaryLabelColor)
    let spaces = label("", size: 12, weight: .medium, color: .systemOrange)
    let open = NSButton(title: "Open", target: nil, action: nil)

    override init(frame frameRect: NSRect) {
        super.init(frame: frameRect)
        let fields: [(String, NSView)] = [
            ("repoCheck", check), ("repoStar", star), ("repoDisclosure", disclosure),
            ("repoCount", count), ("repoName", name), ("repoBranch", branch),
            ("repoPath", path), ("repoSpaces", spaces), ("repoOpen", open),
        ]
        for (id, field) in fields {
            field.identifier = NSUserInterfaceItemIdentifier(id)
            addSubview(field)
        }
        star.isBordered = false
        star.imagePosition = .imageOnly
        star.setButtonType(.pushOnPushOff)
        disclosure.bezelStyle = .disclosure
        disclosure.setButtonType(.pushOnPushOff)
        path.lineBreakMode = .byTruncatingHead
        spaces.lineBreakMode = .byTruncatingTail
        open.bezelStyle = .rounded
        open.controlSize = .small
    }

    required init?(coder: NSCoder) { fatalError("Programmatic cell") }

    override var isFlipped: Bool { true }

    override func layout() {
        super.layout()
        let columns = RepositoryColumns(width: bounds.width)
        let mid = bounds.midY.rounded()
        check.frame = NSRect(x: 8, y: mid - 10, width: 20, height: 20)
        star.frame = NSRect(x: 30, y: mid - 11, width: 24, height: 22)
        disclosure.frame = NSRect(x: 54, y: mid - 9, width: 18, height: 18)
        let linked = star.isHidden
        count.frame = NSRect(x: linked ? 94 : 74, y: mid - 9, width: 32, height: 18)
        let x = RepositoryColumns.nameX + (linked ? 14 : 0)
        let available = max(0, columns.spacesX - x - 14)
        // Reserve text-cell insets as well as glyphs. On narrow windows
        // put long identifiers on separate lines instead of squeezing either
        // one into the gap left by the other.
        let nameWidth = ceil(name.intrinsicContentSize.width) + 12
        let branchWidth = ceil(branch.intrinsicContentSize.width) + 12
        let stack = nameWidth + 12 + branchWidth > available
        let top = stack ? mid - 28 : mid - 19
        name.frame = NSRect(x: x, y: top, width: min(nameWidth, available), height: 19)
        let branchX = stack ? x : x + nameWidth + 12
        branch.frame = NSRect(x: branchX, y: stack ? top + 19 : top + 1,
                              width: x + available - branchX, height: 18)
        path.frame = NSRect(x: x, y: stack ? mid + 10 : mid + 2, width: available, height: 18)
        spaces.frame = NSRect(x: columns.spacesX, y: mid - 9, width: columns.openX - columns.spacesX - 10, height: 18)
        open.frame = NSRect(x: columns.openX, y: mid - 12, width: 60, height: 24)
    }
}

private final class RepositoryTable: NSTableView {
    var openSelection: (() -> Void)?

    override func keyDown(with event: NSEvent) {
        guard isEnabled, selectedRow >= 0,
              let cell = view(atColumn: 0, row: selectedRow, makeIfNecessary: true) as? RepositoryCell else {
            super.keyDown(with: event)
            return
        }
        if event.keyCode == 36 || event.keyCode == 76 {
            openSelection?()
        } else if event.charactersIgnoringModifiers == " " {
            cell.check.performClick(nil)
        } else if !cell.disclosure.isHidden,
                  (event.specialKey == .leftArrow && cell.disclosure.state == .on) ||
                  (event.specialKey == .rightArrow && cell.disclosure.state == .off) {
            cell.disclosure.performClick(nil)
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
    var spaces = [RepoSpace]()
    var favorites = [String]()
    var recent = [String]()
    var openTabs = [String]()
    var browse: RepositoryBrowse = .all
    var allowsOpening = true
    var onFavorite: ((RepoEntry) -> Void)?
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
    private var memberships = [Data: [String]]()
    private var expanded = Set<Family>()
    private var checked = Set<Data>()
    private var focusedPath: String?
    private var updating = false
    private var query: String { search.stringValue.trimmingCharacters(in: .whitespacesAndNewlines) }
    private var hierarchical: Bool { browse == .all || browse == .favorites }

    override init() {
        let stack = NSStackView()
        let list = RepositoryTable()
        view = stack
        table = list
        super.init()

        search.placeholderString = "Find a repository, branch or path"
        search.setAccessibilityLabel("Search repositories and worktrees")
        search.sendsSearchStringImmediately = true
        search.delegate = self
        search.target = self
        search.action = #selector(refresh)
        search.setContentHuggingPriority(.defaultLow, for: .horizontal)

        list.openSelection = { [weak self] in self?.openSelected() }
        list.target = self
        list.doubleAction = #selector(openSelected)
        list.headerView = nil
        list.style = .plain
        list.intercellSpacing = .zero
        list.rowHeight = 60
        list.usesAlternatingRowBackgroundColors = true
        list.setAccessibilityLabel("Main and linked worktrees")
        list.setAccessibilityHelp("Press Space to select a worktree or Return to open its log.")
        let column = NSTableColumn(identifier: NSUserInterfaceItemIdentifier("Repository"))
        column.resizingMask = .autoresizingMask
        list.addTableColumn(column)
        list.columnAutoresizingStyle = .uniformColumnAutoresizingStyle
        list.delegate = self
        list.dataSource = self

        let header = RepositoryHeader(frame: .zero)
        header.title.identifier = NSUserInterfaceItemIdentifier("repoHeader")
        header.spaces.identifier = NSUserInterfaceItemIdentifier("repoSpacesHeader")
        header.addSubview(header.title)
        header.addSubview(header.spaces)
        header.heightAnchor.constraint(equalToConstant: 18).isActive = true
        let scroll = NSScrollView()
        scroll.hasVerticalScroller = true
        scroll.autohidesScrollers = true
        scroll.borderType = .bezelBorder
        scroll.documentView = list
        scroll.setContentHuggingPriority(.defaultLow, for: .vertical)
        stack.orientation = .vertical
        stack.alignment = .leading
        stack.distribution = .fill
        stack.spacing = 6
        for item in [search, header, scroll] {
            stack.addArrangedSubview(item)
            item.widthAnchor.constraint(equalTo: stack.widthAnchor).isActive = true
        }
    }

    func display(_ entries: [RepoEntry], checked: [String], reveal: String? = nil) {
        self.entries = entries
        self.checked = Set(checked.map { Data($0.utf8) })
        children = Dictionary(grouping: entries.filter { !$0.main }, by: Family.init)
        memberships.removeAll(keepingCapacity: true)
        for space in spaces {
            for path in space.paths {
                memberships[Data(path.utf8), default: []].append(space.name)
            }
        }
        if let reveal, let entry = entries.first(where: { $0.location.path.utf8.elementsEqual(reveal.utf8) }) {
            if !entry.main { expanded.insert(Family(entry)) }
            if !matches(entry, query) { search.stringValue = "" }
            focusedPath = reveal
        }
        refresh()
    }

    private func matches(_ entry: RepoEntry, _ filter: String) -> Bool {
        let place = entry.location
        return filter.isEmpty || [place.folder, place.name, place.branch, place.path].contains {
            $0.localizedCaseInsensitiveContains(filter)
        }
    }

    private func filtered(_ filter: String) -> [RepoEntry] {
        // Recent and Open Tabs describe exact checkouts in user order. Adding
        // their siblings would make an unrelated folder look like an open tab.
        if !hierarchical {
            let paths = browse == .tabs ? openTabs : recent
            let byPath = Dictionary(uniqueKeysWithValues: entries.map { (Data($0.location.path.utf8), $0) })
            return paths.compactMap { byPath[Data($0.utf8)] }.filter { matches($0, filter) }
        }
        let parents = Set(entries.filter(\.main).map(Family.init))
        var rows = [RepoEntry]()
        for entry in entries {
            let family = Family(entry)
            if !entry.main && parents.contains(family) { continue }
            if browse == .favorites && (!entry.main || !favorites.containsPath(entry.location.path)) { continue }
            if matches(entry, filter) { rows.append(entry) }
            if entry.main && (!filter.isEmpty || expanded.contains(family)) {
                rows.append(contentsOf: (children[family] ?? []).filter { matches($0, filter) })
            }
        }
        return rows
    }

    @objc func refresh() {
        // Returning to a filter restores a previously focused row without
        // changing the independently checked set or the user's disclosures.
        updating = true
        visible = filtered(query)
        table.deselectAll(nil)
        table.reloadData()
        if !visible.isEmpty {
            let row = focusedPath.flatMap { path in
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
        if !updating {
            focusedPath = selected?.location.path
            onSelection?()
        }
    }

    @objc private func openSelected() {
        guard table.isEnabled, let selected, selected.available else { return }
        onOpen?(selected)
    }

    private func clicked(_ sender: NSButton) -> RepoEntry? {
        guard table.isEnabled, visible.indices.contains(sender.tag) else { return nil }
        let entry = visible[sender.tag]
        focusedPath = entry.location.path
        table.selectRowIndexes(IndexSet(integer: sender.tag), byExtendingSelection: false)
        return entry
    }

    @objc private func openRow(_ sender: NSButton) {
        if let entry = clicked(sender), entry.available && allowsOpening { onOpen?(entry) }
    }

    @objc private func favorite(_ sender: NSButton) {
        if let entry = clicked(sender), entry.main { onFavorite?(entry) }
    }

    @objc private func toggle(_ sender: NSButton) {
        if let entry = clicked(sender) { onToggle?(entry) }
    }

    @objc private func disclose(_ sender: NSButton) {
        guard let entry = clicked(sender) else { return }
        let family = Family(entry)
        if !expanded.insert(family).inserted { expanded.remove(family) }
        refresh()
    }

    func numberOfRows(in tableView: NSTableView) -> Int { visible.count }

    func tableView(_ tableView: NSTableView, viewFor column: NSTableColumn?, row: Int) -> NSView? {
        let entry = visible[row]
        let place = entry.location
        let family = Family(entry)
        let kind = entry.main ? "Main Worktree" : "Linked Worktree"
        let linked = children[family] ?? []
        let cell = RepositoryCell(frame: .zero)
        let buttons: [(NSButton, Selector)] = [
            (cell.check, #selector(toggle(_:))), (cell.disclosure, #selector(disclose(_:))),
            (cell.star, #selector(favorite(_:))), (cell.open, #selector(openRow(_:))),
        ]
        for (button, action) in buttons {
            button.tag = row
            button.target = self
            button.action = action
        }
        let key = Data(place.path.utf8)
        cell.check.state = checked.contains(key) ? .on : .off
        cell.check.isEnabled = entry.available || cell.check.state == .on
        cell.check.setAccessibilityLabel("\(kind), \(place.folder), \(place.branch), \(place.path)")
        cell.star.isHidden = !entry.main
        let marked = favorites.containsPath(place.path)
        cell.star.state = marked ? .on : .off
        cell.star.image = NSImage(systemSymbolName: marked ? "star.fill" : "star", accessibilityDescription: nil)
        cell.star.contentTintColor = marked ? .systemYellow : .secondaryLabelColor
        let starTitle = marked ? "Remove from Favorites" : "Add to Favorites"
        cell.star.toolTip = starTitle
        cell.star.setAccessibilityLabel("\(starTitle) · \(place.folder)")
        cell.star.isEnabled = onFavorite != nil && (entry.available || marked)
        cell.disclosure.isHidden = !entry.main || linked.isEmpty || !hierarchical || !query.isEmpty
        cell.disclosure.state = expanded.contains(family) ? .on : .off
        cell.disclosure.setAccessibilityLabel("Show or hide \(linked.count) linked worktrees for \(place.folder)")
        if !entry.main {
            cell.count.stringValue = "↳"
        } else if !cell.disclosure.isHidden {
            cell.count.stringValue = "+\(linked.count)"
        }
        cell.name.stringValue = place.folder
        cell.branch.stringValue = place.branch
        cell.path.stringValue = place.path
        cell.open.isEnabled = entry.available && allowsOpening
        cell.open.setAccessibilityLabel("Open log for \(place.folder) · \(place.branch)")

        let groups = memberships[key] ?? []
        if !entry.available {
            cell.spaces.stringValue = "Unavailable"
            cell.spaces.textColor = .systemRed
        } else if !groups.isEmpty {
            cell.spaces.stringValue = groups.joined(separator: " · ")
        } else {
            // A folded parent's summary never claims membership for the parent.
            let shared = !cell.disclosure.isHidden && !expanded.contains(family) ?
                linked.filter { memberships[Data($0.location.path.utf8)] != nil }.count : 0
            cell.spaces.stringValue = shared > 0 ? "↳ \(shared) linked" : "—"
            if shared == 0 { cell.spaces.textColor = .secondaryLabelColor }
        }
        cell.spaces.toolTip = groups.isEmpty ? cell.spaces.stringValue : groups.joined(separator: "\n")
        for field in [cell.name, cell.branch, cell.path] { field.toolTip = field.stringValue }
        cell.toolTip = "\(kind)  ·  \(place.branch)\n\(place.path)"
        return cell
    }
}
