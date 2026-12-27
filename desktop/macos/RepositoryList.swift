import AppKit

// The longest path or branch must never move the action and membership
// columns. The header and every row use the table's actual available width.
private struct RepositoryColumns {
    let nameX: CGFloat
    let spacesX: CGFloat
    let openX: CGFloat

    init(width: CGFloat, compact: Bool) {
        nameX = compact ? 82 : 108
        openX = compact ? width : width - 68
        spacesX = compact ? width : openX - min(260, max(104, (width * 0.19).rounded())) - 10
    }
}

private final class RepositoryHeader: NSView {
    var compact = false {
        didSet {
            spaces.isHidden = compact
            needsLayout = true
        }
    }
    let title = label("Repository / Worktree", size: 12, weight: .semibold, color: .secondaryLabelColor)
    let spaces = label("Spaces", size: 12, weight: .semibold, color: .secondaryLabelColor)

    override func layout() {
        super.layout()
        let columns = RepositoryColumns(width: bounds.width, compact: compact)
        let x = columns.nameX
        title.frame = NSRect(x: x, y: 0, width: max(0, columns.spacesX - x - 8), height: bounds.height)
        spaces.frame = compact ? .zero : NSRect(x: columns.spacesX, y: 0, width: 90, height: bounds.height)
    }
}

private final class RepositoryCell: NSView {
    var linked = false
    var compact = false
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
        let columns = RepositoryColumns(width: bounds.width, compact: compact)
        let mid = bounds.midY.rounded()
        check.frame = NSRect(x: 8, y: mid - 10, width: 20, height: 20)
        star.frame = NSRect(x: 30, y: mid - 11, width: 24, height: 22)
        disclosure.frame = NSRect(x: compact ? 28 : 54, y: mid - 9, width: 18, height: 18)
        let countX = columns.nameX - (linked ? 14 : 34)
        count.frame = NSRect(x: countX, y: mid - 9, width: linked ? 24 : 32, height: 18)
        let x = columns.nameX + (linked ? 14 : 0)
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
        if !compact {
            spaces.frame = NSRect(x: columns.spacesX, y: mid - 9, width: columns.openX - columns.spacesX - 10, height: 18)
            open.frame = NSRect(x: columns.openX, y: mid - 12, width: 60, height: 24)
        }
    }
}

private final class RepositoryTable: NSTableView {
    var openSelection: (() -> Void)?
    var menuForRow: ((Int) -> NSMenu?)?

    override func menu(for event: NSEvent) -> NSMenu? {
        let hit = row(at: convert(event.locationInWindow, from: nil))
        guard isEnabled, hit >= 0 else { return nil }
        return menuForRow?(hit)
    }

    override func keyDown(with event: NSEvent) {
        guard isEnabled, window?.firstResponder === self,
              event.modifierFlags.intersection([.command, .control, .option]).isEmpty, selectedRow >= 0,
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
    var manager = RepoManagerState()
    var spaces = [RepoSpace]()
    var favorites = [String]()
    var recent = [String]()
    var openTabs = [String]()
    var browse: RepositoryBrowse = .all
    var allowsOpening = true
    var allowsEditing = true
    var compact = false {
        didSet {
            guard compact != oldValue else { return }
            header.compact = compact
            table.setAccessibilityHelp(compact ? "Press Space or Return to select a worktree." :
                "Press Space to select a worktree or Return to open its log.")
            table.reloadData()
        }
    }
    var pathOrder = false {
        didSet { if pathOrder != oldValue { refresh() } }
    }
    var onMoveFamily: ((String, String, Bool) -> Void)?
    var onFavorite: ((RepoEntry) -> Void)?
    var onOpen: ((RepoEntry) -> Void)?
    var onToggle: ((RepoEntry) -> Void)?
    var onSelection: (() -> Void)?
    var onMenu: ((Int) -> NSMenu?)?
    var selected: RepoEntry? {
        visible.indices.contains(table.selectedRow) ? visible[table.selectedRow] : nil
    }

    // Forget acts on the highlighted rows, independently of the checkboxes
    // used to compose a space. A filtered-out row cannot be forgotten.
    var selectedEntries: [RepoEntry] {
        table.selectedRowIndexes.compactMap { visible.indices.contains($0) ? visible[$0] : nil }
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

    private let header = RepositoryHeader(frame: .zero)
    private static let dragType = NSPasteboard.PasteboardType("com.agi-friendly.super-git.repository-family")
    private var draggingRow: Int?
    private var entries = [RepoEntry]()
    private var children = [Family: [RepoEntry]]()
    private var memberships = [Data: [String]]()
    private var expanded = Set<Family>()
    private var checked = Set<Data>()
    private var focusedPath: String?
    private static let cellID = NSUserInterfaceItemIdentifier("WorktreeRow")
    private var initialRows = [RepositoryCell]()

    // Allocate only a viewport of empty controls alongside Work. Binding
    // data, filesystem verification and constructing further rows are lazy.
    func prepareRows() {
        guard entries.isEmpty, initialRows.isEmpty else { return }
        initialRows = (0..<10).map { _ in RepositoryCell(frame: .zero) }
    }

    func reset(recent: [String]) {
        self.recent = recent
        browse = .all
        expanded.removeAll()
        focusedPath = nil
        search.stringValue = ""
    }

    private var updating = false
    private var query: String { search.stringValue.trimmingCharacters(in: .whitespacesAndNewlines) }
    private var hierarchical: Bool { browse == .all || browse == .favorites }

    override init() {
        let stack = NSStackView()
        let list = RepositoryTable()
        view = stack
        table = list
        super.init()

        search.placeholderString = "Find a repository, alias, branch or path"
        search.setAccessibilityLabel("Search repositories and worktrees")
        search.sendsSearchStringImmediately = true
        search.delegate = self
        search.target = self
        search.action = #selector(refresh)
        search.setContentHuggingPriority(.defaultLow, for: .horizontal)

        list.openSelection = { [weak self] in self?.openSelected() }
        list.menuForRow = { [weak self] in self?.onMenu?($0) }
        list.target = self
        list.doubleAction = #selector(openSelected)
        list.headerView = nil
        list.allowsMultipleSelection = true
        list.registerForDraggedTypes([Self.dragType])
        list.setDraggingSourceOperationMask(.move, forLocal: true)
        list.setDraggingSourceOperationMask([], forLocal: false)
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

    func display(_ entries: [RepoEntry], checked: [String], reveal: String? = nil, preserveSelection: Bool = false) {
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
        if preserveSelection {
            let picked = Set(selectedEntries.map { Data($0.location.path.utf8) })
            rebuild(preserving: picked)
        } else {
            refresh()
        }
    }

    private func matches(_ entry: RepoEntry, _ filter: String) -> Bool {
        let place = entry.location
        return filter.isEmpty || manager.alias(for: place)?.localizedCaseInsensitiveContains(filter) == true ||
            [place.folder, place.name, place.branch, place.path].contains {
                $0.localizedCaseInsensitiveContains(filter)
            }
    }

    private func pathPrecedes(_ left: RepoEntry, _ right: RepoEntry) -> Bool {
        left.location.path.utf8.lexicographicallyPrecedes(right.location.path.utf8)
    }

    private func filtered(_ filter: String) -> [RepoEntry] {
        // Recent and Open Tabs describe exact checkouts in user order. Adding
        // their siblings would make an unrelated folder look like an open tab.
        if !hierarchical {
            let paths = browse == .tabs ? openTabs : recent
            let byPath = Dictionary(uniqueKeysWithValues: entries.map { (Data($0.location.path.utf8), $0) })
            return paths.compactMap { byPath[Data($0.utf8)] }.filter { matches($0, filter) }
        }
        let byPath = pathOrder && browse == .all
        let ordered = byPath ? entries.sorted(by: pathPrecedes) : entries
        let parents = Set(entries.filter(\.main).map(Family.init))
        let linked = byPath ? Dictionary(grouping: ordered.filter { !$0.main }, by: Family.init) : children
        var shown = Set<Family>()
        var rows = [RepoEntry]()
        for entry in ordered {
            let family = Family(entry)
            if browse == .favorites && (!entry.main || !favorites.containsPath(entry.location.path)) { continue }
            if !entry.main {
                if parents.contains(family) { continue }
                // A family discovered via linked checkouts may have no
                // registered main. Its first sorted child anchors the group.
                if byPath {
                    guard shown.insert(family).inserted else { continue }
                    rows.append(contentsOf: (linked[family] ?? []).filter { matches($0, filter) })
                } else if matches(entry, filter) {
                    rows.append(entry)
                }
                continue
            }
            if matches(entry, filter) { rows.append(entry) }
            if !filter.isEmpty || expanded.contains(family) {
                rows.append(contentsOf: (linked[family] ?? []).filter { matches($0, filter) })
            }
        }
        return rows
    }

    @objc func refresh() { rebuild(preserving: nil) }

    private func rebuild(preserving selected: Set<Data>?) {
        // Returning to a filter restores a previously focused row without
        // changing the independently checked set or the user's disclosures.
        updating = true
        draggingRow = nil
        visible = filtered(query)
        table.deselectAll(nil)
        table.reloadData()
        if let selected {
            // Background verification can change a branch filter. Never
            // transfer a multi-selection to whatever now occupies its rows.
            let kept = IndexSet(visible.indices.filter { selected.contains(Data(visible[$0].location.path.utf8)) })
            table.selectRowIndexes(kept, byExtendingSelection: false)
        } else if !visible.isEmpty {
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
        guard !textView.hasMarkedText(), selected != nil,
              command == #selector(NSResponder.moveDown(_:)) else { return false }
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
        if compact { onToggle?(selected) } else { onOpen?(selected) }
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

    private var allowsReorder: Bool {
        table.isEnabled && browse == .all && !compact && !pathOrder && query.isEmpty && onMoveFamily != nil
    }

    @discardableResult
    func moveFamily(from: Int, to: Int, after: Bool) -> Bool {
        guard allowsReorder, from != to, visible.indices.contains(from), visible.indices.contains(to),
              visible[from].main, visible[to].main, let onMoveFamily else { return false }
        let source = visible[from].location.path
        focusedPath = source
        onMoveFamily(source, visible[to].location.path, after)
        return true
    }

    func tableView(_ tableView: NSTableView, pasteboardWriterForRow row: Int) -> NSPasteboardWriting? {
        guard allowsReorder, table.numberOfSelectedRows <= 1, visible.indices.contains(row),
              visible[row].main else { return nil }
        // A drag never publishes repository paths. The row is local to this
        // table and expires whenever the displayed catalog changes.
        let marker = NSPasteboardItem()
        guard marker.setString("move", forType: Self.dragType) else { return nil }
        draggingRow = row
        return marker
    }

    private func destination(_ info: NSDraggingInfo, row: Int, operation: NSTableView.DropOperation)
        -> (source: Int, target: Int, after: Bool)? {
        guard allowsReorder, (info.draggingSource as? NSTableView) === table, let source = draggingRow,
              row >= 0, row <= visible.count else { return nil }
        if operation == .above, row < visible.count, visible[row].main {
            return source == row ? nil : (source, row, false)
        }

        // Dropping among expanded children must never split the family.
        let anchor = operation == .above ? row - 1 : row
        guard visible.indices.contains(anchor) else { return nil }
        let family = Family(visible[anchor])
        guard let target = visible[...anchor].lastIndex(where: { $0.main && Family($0) == family }),
              source != target else { return nil }
        return (source, target, true)
    }

    func tableView(_ tableView: NSTableView, validateDrop info: NSDraggingInfo, proposedRow row: Int,
                   proposedDropOperation operation: NSTableView.DropOperation) -> NSDragOperation {
        guard let drop = destination(info, row: row, operation: operation) else { return [] }
        var boundary = drop.target
        if drop.after {
            let family = Family(visible[boundary])
            boundary += 1
            while boundary < visible.count && !visible[boundary].main && Family(visible[boundary]) == family {
                boundary += 1
            }
        }
        tableView.setDropRow(boundary, dropOperation: .above)
        return .move
    }

    func tableView(_ tableView: NSTableView, acceptDrop info: NSDraggingInfo, row: Int,
                   dropOperation operation: NSTableView.DropOperation) -> Bool {
        guard let drop = destination(info, row: row, operation: operation) else { return false }
        return moveFamily(from: drop.source, to: drop.target, after: drop.after)
    }

    func numberOfRows(in tableView: NSTableView) -> Int { visible.count }

    func tableView(_ tableView: NSTableView, viewFor column: NSTableColumn?, row: Int) -> NSView? {
        let entry = visible[row]
        let place = entry.location
        let family = Family(entry)
        let kind = entry.main ? "Main Worktree" : "Linked Worktree"
        let linked = children[family] ?? []
        let reused = table.makeView(withIdentifier: Self.cellID, owner: self) as? RepositoryCell
        let cell = reused ?? initialRows.popLast() ?? RepositoryCell(frame: .zero)
        cell.identifier = Self.cellID
        cell.count.stringValue = ""
        cell.branch.textColor = .systemBlue
        cell.spaces.textColor = .systemOrange
        cell.needsLayout = true
        cell.compact = compact
        cell.linked = !entry.main
        cell.spaces.isHidden = compact
        cell.open.isHidden = compact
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
        cell.check.isEnabled = allowsEditing && (entry.available || cell.check.state == .on)
        let display = manager.displayFolder(for: place)
        cell.check.setAccessibilityLabel("\(kind), \(display), \(place.branch), \(place.path)")
        cell.star.isHidden = compact || !entry.main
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
        cell.name.stringValue = display
        var flags = [String]()
        if let member = entry.member {
            if member.locked { flags.append("Locked") }
            if !entry.available { flags.append(member.status.capitalized) }
        }
        if entry.main, let grant = manager.tracking(place) {
            flags.append(grant.paused ? "Paused" : "Tracking")
        }
        cell.branch.stringValue = ([place.branch] + flags).joined(separator: "  ·  ")
        cell.path.stringValue = place.path
        cell.open.isEnabled = entry.available && allowsOpening
        cell.open.setAccessibilityLabel("Open log for \(display) · \(place.branch)")

        let groups = memberships[key] ?? []
        if !entry.available {
            cell.spaces.stringValue = entry.member.map { "Unavailable · " + $0.status.capitalized } ?? "Unavailable"
            cell.spaces.textColor = .systemRed
            if compact {
                cell.branch.stringValue = "Unavailable · " + cell.branch.stringValue
                cell.branch.textColor = .systemRed
            }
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
        cell.toolTip = "\(kind)  ·  \(display)  ·  \(place.branch)\n\(place.path)"
        return cell
    }
}
