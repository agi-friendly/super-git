import AppKit

@MainActor
final class SpacePicker: NSObject, NSTableViewDataSource, NSTableViewDelegate, NSTextFieldDelegate {
    let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 1190, height: 630),
                          styleMask: [.titled, .resizable], backing: .buffered, defer: false)
    let repositories = RepositoryList()
    let spaces = NSTableView()
    let members = NSTableView()
    let name = NSTextField()
    let open = NSButton(title: "Open Log", target: nil, action: nil)
    let tabs = NSButton(title: "Open Tabs", target: nil, action: nil)
    let add = NSButton(title: "Add Folders…", target: nil, action: nil)
    let plus = NSButton(title: "+", target: nil, action: nil)
    let saveAs = NSButton(title: "Save Tabs as Repo Space…", target: nil, action: nil)
    let replace = NSButton(title: "Update Space…", target: nil, action: nil)
    let spaceUp = NSButton(title: "↑", target: nil, action: nil)
    let spaceDown = NSButton(title: "↓", target: nil, action: nil)
    let up = NSButton(title: "↑", target: nil, action: nil)
    let down = NSButton(title: "↓", target: nil, action: nil)
    let remove = NSButton(title: "Close Tab", target: nil, action: nil)
    let apply = NSButton(title: "Apply Tabs", target: nil, action: nil)
    let cancel = NSButton(title: "Cancel", target: nil, action: nil)
    let status = label("", size: 13, weight: .medium)
    private let heading = label("", size: 15, weight: .semibold)
    private let count = label("", size: 12, weight: .medium, color: .secondaryLabelColor)
    private let hint = label("", size: 12, color: .secondaryLabelColor)
    private var loading = false
    private var refreshing = false
    private var closed = false
    private(set) var state: RepoManagerState
    private(set) var paths: [String]
    private var original: [String]
    private let known: [Location]
    private let store: (RepoManagerState, [String]) throws -> Void
    private let finish: (Bool) -> Void
    var settled: () -> Void = {}

    // Changes in the right column stay local until the labeled action. Saving
    // an order in the sidebar never publishes pending membership edits.
    private enum Mode: Equatable {
        case tabs, create, saved(UUID), update(UUID)
    }
    private var mode = Mode.tabs
    private var selectedSpace: Int? {
        guard case .saved(let id) = mode else { return nil }
        return state.spaces.firstIndex { $0.id == id }
    }
    private var editing: Bool {
        if case .update = mode { return true }
        return mode == .create
    }
    private var pending: Bool {
        if let i = selectedSpace { return !paths.samePaths(state.spaces[i].paths) }
        return editing || !paths.samePaths(original)
    }

    init(state: RepoManagerState, tabs: [String], known: [Location],
         store: @escaping (RepoManagerState, [String]) throws -> Void,
         finish: @escaping (Bool) -> Void) {
        self.state = state
        self.paths = tabs
        original = tabs
        self.known = known
        self.store = store
        self.finish = finish
        super.init()
        configure()
        repositories.onToggle = { [weak self] in self?.toggle($0) }
        repositories.onOpen = { [weak self] in self?.openEntry($0) }
        repositories.onSelection = { [weak self] in self?.controls() }
        refresh()
    }

    private func column(_ views: [NSView]) -> NSStackView {
        let stack = NSStackView(views: views)
        stack.orientation = .vertical
        stack.distribution = .fill
        stack.alignment = .leading
        stack.spacing = 10
        stack.detachesHiddenViews = true
        for view in views { view.widthAnchor.constraint(equalTo: stack.widthAnchor).isActive = true }
        return stack
    }

    private func row(_ views: [NSView]) -> NSStackView {
        let stack = NSStackView(views: views)
        stack.distribution = .fill
        stack.spacing = 8
        stack.detachesHiddenViews = true
        return stack
    }

    private func list(_ table: NSTableView, _ title: String) -> NSScrollView {
        table.headerView = nil
        table.setAccessibilityLabel(title)
        let column = NSTableColumn(identifier: NSUserInterfaceItemIdentifier(title))
        column.resizingMask = .autoresizingMask
        table.addTableColumn(column)
        table.columnAutoresizingStyle = .uniformColumnAutoresizingStyle
        table.rowHeight = table === spaces ? 35 : 48
        table.usesAlternatingRowBackgroundColors = true
        table.delegate = self
        table.dataSource = self
        let scroll = NSScrollView()
        scroll.documentView = table
        scroll.borderType = .bezelBorder
        scroll.hasVerticalScroller = true
        scroll.autohidesScrollers = true
        scroll.setContentHuggingPriority(.defaultLow, for: .vertical)
        return scroll
    }

    private func configure() {
        window.title = "Repo Manager"
        window.isReleasedWhenClosed = false
        window.isRestorable = false
        window.contentMinSize = NSSize(width: 1080, height: 530)
        let actions: [(NSButton, Selector)] = [
            (tabs, #selector(showTabs)), (plus, #selector(create)), (add, #selector(chooseFolders)),
            (open, #selector(openSelected)), (saveAs, #selector(saveTabs)), (replace, #selector(updateSpace)),
            (spaceUp, #selector(moveSpace)), (spaceDown, #selector(moveSpace)),
            (up, #selector(movePath)), (down, #selector(movePath)), (remove, #selector(removePath)),
            (apply, #selector(commit)), (cancel, #selector(cancelled)),
        ]
        for (button, selector) in actions { button.target = self; button.action = selector }
        for (button, help) in [(spaceUp, "Move space up"), (spaceDown, "Move space down"),
                               (up, "Move worktree up"), (down, "Move worktree down"), (plus, "Create Repo Space")] {
            button.setAccessibilityLabel(help)
            button.toolTip = help
        }
        apply.bezelColor = .systemBlue
        plus.bezelColor = .controlAccentColor
        cancel.keyEquivalent = "\u{1b}"
        add.isHidden = Trial.demoRoot != nil
        name.placeholderString = "Repo Space name"
        name.setAccessibilityLabel("Repo Space name")
        name.delegate = self
        name.target = self
        name.action = #selector(commit)
        let left = column([tabs, row([label("Repo Spaces", size: 15, weight: .semibold), NSView(), plus]),
                           list(spaces, "Repo Spaces"), row([spaceUp, spaceDown, NSView()])])
        left.widthAnchor.constraint(equalToConstant: 192).isActive = true
        let center = column([row([label("All Repositories", size: 15, weight: .semibold), NSView(), add]),
                             repositories.view, row([hint, NSView(), open])])
        let right = column([row([heading, NSView(), count]), name, list(members, "Ordered worktrees"),
                            row([up, down, NSView(), remove])])
        right.widthAnchor.constraint(equalToConstant: 306).isActive = true
        let panes = row([left, center, right])
        panes.spacing = 16
        panes.alignment = .top
        for pane in [left, center, right] { pane.heightAnchor.constraint(equalTo: panes.heightAnchor).isActive = true }
        let top = row([label("Repo Manager", size: 22, weight: .bold), NSView(), saveAs, replace])
        let footer = row([status, NSView(), cancel, apply])
        status.setContentHuggingPriority(.defaultLow, for: .horizontal)
        let body = Surface(views: [top, panes, footer])
        body.orientation = .vertical
        body.alignment = .leading
        body.distribution = .fill
        body.spacing = 16
        body.edgeInsets = NSEdgeInsets(top: 18, left: 20, bottom: 18, right: 20)
        for view in body.arrangedSubviews {
            view.widthAnchor.constraint(equalTo: body.widthAnchor, constant: -40).isActive = true
        }
        window.contentView = body
        window.setContentSize(NSSize(width: 1190, height: 630))
        window.initialFirstResponder = repositories.search
    }

    func load() {
        let roots = original + state.spaces.flatMap(\.paths)
        read(roots, adding: false)
    }

    @objc private func chooseFolders() {
        guard Trial.demoRoot == nil, !loading else { return }
        let dialog = NSOpenPanel()
        dialog.canChooseDirectories = true
        dialog.canChooseFiles = false
        dialog.allowsMultipleSelection = true
        dialog.prompt = "Add Folders"
        dialog.beginSheetModal(for: window) { [weak self] response in
            if response == .OK { self?.addFolders(dialog.urls.map(\.path)) }
        }
    }

    func addFolders(_ paths: [String]) { read(paths, adding: true) }

    private func read(_ roots: [String], adding: Bool) {
        guard !loading, !closed else { return }
        loading = true
        message("Checking local worktree identities…")
        controls()
        let snapshot = state
        let prior = known
        DispatchQueue.global(qos: .userInitiated).async { [weak self] in
            let catalog = RepoCatalog(state: snapshot, known: prior, requested: roots, adding: adding)
            DispatchQueue.main.async { [weak self] in
                guard let self, !self.closed else { return }
                self.loading = false
                var next = self.state
                next.entries = catalog.entries
                if self.persist(next, tabs: self.original) {
                    let missing = next.entries.filter { !$0.available }.count
                    if catalog.refused > 0 || missing > 0 {
                        self.message("Unavailable or changed folders were not opened. Saved paths are kept.", warning: true)
                    } else if adding {
                        self.message("Folders registered. Double-click a worktree to open its log.")
                    } else {
                        self.message("Check worktrees to edit the list. Apply to change Open Tabs.")
                    }
                }
                self.refresh(reveal: catalog.reveal)
                self.settled()
            }
        }
    }

    private func message(_ text: String, warning: Bool = false) {
        status.stringValue = text
        status.toolTip = text
        status.textColor = warning ? .systemOrange : .secondaryLabelColor
    }

    private func persist(_ next: RepoManagerState, tabs: [String]) -> Bool {
        do {
            try store(next, tabs)
            state = next
            original = tabs
            return true
        } catch {
            message("Could not save this change. " + error.localizedDescription, warning: true)
            return false
        }
    }

    private func refresh(reveal: String? = nil, member: Int? = nil) {
        refreshing = true
        spaces.reloadData()
        if let i = selectedSpace { spaces.selectRowIndexes([i], byExtendingSelection: false) }
        else { spaces.deselectAll(nil) }
        members.reloadData()
        if let member, paths.indices.contains(member) {
            members.selectRowIndexes([member], byExtendingSelection: false)
            members.scrollRowToVisible(member)
        }
        repositories.display(state.entries, checked: paths, reveal: reveal)
        refreshing = false
        controls()
    }

    private func controls() {
        let i = selectedSpace
        let row = members.selectedRow
        let unlocked = !loading && !closed
        tabs.title = "Open Tabs  ·  \(original.count)"
        tabs.state = mode == .tabs ? .on : .off
        tabs.isEnabled = unlocked && !pending
        tabs.bezelColor = mode == .tabs ? .controlAccentColor : nil
        spaces.isEnabled = unlocked && !pending
        plus.isEnabled = unlocked && !pending
        spaceUp.isEnabled = unlocked && (i ?? 0) > 0
        spaceDown.isEnabled = unlocked && (i ?? state.spaces.count) + 1 < state.spaces.count
        up.isEnabled = unlocked && row > 0
        down.isEnabled = unlocked && row >= 0 && row + 1 < paths.count
        remove.isEnabled = unlocked && paths.indices.contains(row)
        remove.title = mode == .tabs ? "Close Tab" : "Remove from Space"
        add.isEnabled = unlocked
        open.isEnabled = unlocked && mode == .tabs && repositories.selected?.available == true
        saveAs.isEnabled = unlocked && mode == .tabs && !paths.isEmpty
        replace.isHidden = state.current == nil
        replace.isEnabled = unlocked && mode == .tabs && !paths.isEmpty &&
            state.current?.paths.samePaths(paths) == false
        repositories.table.isEnabled = unlocked
        count.stringValue = "\(paths.count) / \(RepoManagerState.limit)"
        name.isHidden = mode != .create
        let title = name.stringValue.trimmingCharacters(in: .whitespacesAndNewlines)
        let validName = !title.isEmpty && title.count <= 64 &&
            !state.spaces.contains { $0.name.localizedCaseInsensitiveCompare(title) == .orderedSame }
        cancel.title = mode == .tabs && !pending ? "Done" : "Cancel"
        hint.stringValue = mode == .tabs ? "Double-click to open. Space to select." : "Check folders to edit this space."
        switch mode {
        case .tabs:
            heading.stringValue = "Open Tabs"
            apply.title = "Apply Tabs"
        case .saved:
            heading.stringValue = i.map { state.spaces[$0].name } ?? ""
            apply.title = pending ? "Save Changes" : "Open Space"
        case .create:
            heading.stringValue = "New Repo Space"
            apply.title = "Create Space"
        case .update(let id):
            heading.stringValue = state.spaces.first { $0.id == id }?.name ?? ""
            apply.title = "Update Space"
        }
        apply.isEnabled = unlocked && (mode == .tabs || !paths.isEmpty) && (mode != .create || validName)
    }

    func controlTextDidChange(_ obj: Notification) {
        controls()
        message("Choose a unique name up to 64 characters and at least one worktree.")
    }

    @objc private func showTabs() {
        guard !pending else { return }
        mode = .tabs
        paths = original
        refresh()
    }

    @objc private func create() { beginCreation([]) }
    @objc private func saveTabs() { beginCreation(paths) }
    private func beginCreation(_ initial: [String]) {
        mode = .create
        paths = initial
        name.stringValue = ""
        repositories.search.stringValue = ""
        message("Name the space and check worktrees. Changing the search keeps your choices.")
        refresh()
        window.makeFirstResponder(name)
    }

    @objc private func updateSpace() {
        guard let current = state.current else { return }
        mode = .update(current.id)
        message("Replace “\(current.name)” with the worktrees on the right? Other spaces will stay unchanged.")
        refresh()
    }

    @objc private func moveSpace(_ sender: NSButton) {
        guard let index = selectedSpace else { return }
        let destination = index + (sender === spaceUp ? -1 : 1)
        guard state.spaces.indices.contains(destination) else { return }
        var next = state
        next.spaces.swapAt(index, destination)
        if persist(next, tabs: original) {
            message("Space order saved.")
            refresh()
            spaces.scrollRowToVisible(destination)
        }
    }

    @objc private func movePath(_ sender: NSButton) {
        let row = members.selectedRow
        let destination = row + (sender === up ? -1 : 1)
        guard paths.indices.contains(row), paths.indices.contains(destination) else { return }
        paths.swapAt(row, destination)
        changed(row: destination)
    }

    private func toggle(_ entry: RepoEntry) {
        guard !loading else { return }
        let path = entry.location.path
        if let i = paths.indexOfPath(path) {
            paths.remove(at: i)
        } else {
            guard entry.available else {
                message("This checkout is unavailable. Its saved identity was kept.", warning: true)
                refresh()
                return
            }
            guard paths.count < RepoManagerState.limit else {
                message("This trial displays up to \(RepoManagerState.limit) open tabs.", warning: true)
                refresh()
                return
            }
            paths.append(path)
        }
        changed(row: paths.count - 1)
    }

    @objc private func removePath() {
        let row = members.selectedRow
        guard paths.indices.contains(row) else { return }
        paths.remove(at: row)
        changed(row: min(row, paths.count - 1))
    }

    private func changed(row: Int) {
        message(mode == .tabs ? "Only Open Tabs will change. Saved spaces stay as they are." :
                "Only this space will change. Folders and other spaces stay as they are.")
        refresh(member: row)
    }

    @objc private func openSelected() {
        if let selected = repositories.selected { openEntry(selected) }
    }

    private func openEntry(_ entry: RepoEntry) {
        guard !loading, entry.available else {
            message("This checkout is unavailable. Reconnect the original folder.", warning: true)
            return
        }
        guard mode == .tabs else { toggle(entry); return }
        let path = entry.location.path
        if !paths.containsPath(path) {
            guard paths.count < RepoManagerState.limit else {
                message("Close a tab before opening another worktree.", warning: true)
                return
            }
            paths.append(path)
        }
        var next = state
        next.remember(path)
        complete(next, paths)
    }

    @objc private func commit() {
        guard apply.isEnabled else { return }
        var next = state
        var result = paths
        switch mode {
        case .tabs:
            if !paths.containsPath(state.viewing ?? "") { next.remember(paths.first) }
        case .create:
            let title = name.stringValue.trimmingCharacters(in: .whitespacesAndNewlines)
            let space = RepoSpace(name: title, paths: paths)
            next.spaces.append(space)
            next.active = space.id
            next.remember(paths.containsPath(state.viewing ?? "") ? state.viewing : paths.first)
        case .saved(let id), .update(let id):
            guard let index = state.spaces.firstIndex(where: { $0.id == id }) else { return }
            let prior = state.spaces[index]
            next.spaces[index].paths = paths
            if pending && mode == .saved(id) && (id != state.active || !original.samePaths(prior.paths)) {
                // Editing an inactive space must not replace a working layout.
                result = original
            } else {
                next.active = id
                next.remember(next.spaces[index].destination)
            }
        }
        complete(next, result)
    }

    private func complete(_ next: RepoManagerState, _ result: [String]) {
        guard persist(next, tabs: result) else { return }
        closed = true
        finish(true)
    }

    @objc private func cancelled() {
        if mode != .tabs || pending {
            mode = .tabs
            paths = original
            message("Pending changes discarded. Registered folders are still available.")
            refresh()
            return
        }
        closed = true
        finish(false)
    }

    func numberOfRows(in tableView: NSTableView) -> Int {
        tableView === spaces ? state.spaces.count : paths.count
    }

    func tableViewSelectionDidChange(_ notification: Notification) {
        guard !refreshing, let table = notification.object as? NSTableView else { return }
        guard table === spaces else { controls(); return }
        let i = table.selectedRow
        guard state.spaces.indices.contains(i), !pending else {
            refresh()
            return
        }
        let space = state.spaces[i]
        mode = .saved(space.id)
        paths = space.paths
        message("Open this space or edit its ordered worktrees. Changes require Save Changes.")
        refresh()
    }

    func tableView(_ tableView: NSTableView, viewFor column: NSTableColumn?, row: Int) -> NSView? {
        if tableView === spaces {
            let item = state.spaces[row]
            let field = label(item.name, weight: .medium)
            field.toolTip = item.name
            let badge = label("\(item.paths.count)", color: .secondaryLabelColor)
            badge.setContentHuggingPriority(.required, for: .horizontal)
            return self.row([field, NSView(), badge])
        }
        let path = paths[row]
        let item = state.entry(path)
        let title = item?.location.folder ?? URL(fileURLWithPath: path).lastPathComponent
        let detail = item?.available == true ? item?.location.branch ?? "" : "Unavailable"
        let field = label("\(row + 1). \(title)   ·   \(detail)", weight: .medium,
                          color: item?.available == true ? .labelColor : .systemRed)
        let line = label(path, size: 11, color: .secondaryLabelColor)
        line.lineBreakMode = .byTruncatingHead
        let stack = NSStackView(views: [field, line])
        stack.orientation = .vertical
        stack.alignment = .leading
        stack.spacing = 2
        stack.toolTip = path
        return stack
    }
}
