import AppKit

@MainActor
final class SpacePicker: NSObject, NSTableViewDataSource, NSTableViewDelegate, NSTextFieldDelegate {
    let window: NSWindow
    private let workView: NSView
    private let workTitle: String
    let modes = workModes(selected: 1)
    let feedback = FolderFeedback()
    let roots = NSPopUpButton()
    let rescan = NSButton(title: "Rescan", target: nil, action: nil)
    private(set) var discovery: DiscoveryPanel?
    let all = NSButton(title: "All Repositories", target: nil, action: nil)
    let favorites = NSButton(title: "Favorites", target: nil, action: nil)
    let recent = NSButton(title: "Recent", target: nil, action: nil)
    private let scope = label("All Repositories", size: 18, weight: .semibold)
    private let context = label("", weight: .medium, color: .secondaryLabelColor)
    private var editor: NSStackView!
    var showsEditor: Bool { !editor.isHidden }
    let repositories = RepositoryList()
    let spaces = NSTableView()
    let members = NSTableView()
    let name = NSTextField()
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

    init(window: NSWindow, state: RepoManagerState, tabs: [String], known: [Location], recentPaths: [String],
         store: @escaping (RepoManagerState, [String]) throws -> Void,
         finish: @escaping (Bool) -> Void) {
        self.window = window
        workView = window.contentView!
        workTitle = window.title
        repositories.recent = recentPaths
        self.state = state
        self.paths = tabs
        original = tabs
        self.known = known
        self.store = store
        self.finish = finish
        super.init()
        configure()
        repositories.onToggle = { [weak self] in self?.toggle($0) }
        repositories.onFavorite = { [weak self] in self?.favorite($0) }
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
        window.makeFirstResponder(nil)
        modes.target = self
        modes.action = #selector(switchMode)
        feedback.retry.target = self
        feedback.retry.action = #selector(chooseFolders)
        feedback.scan.target = self
        feedback.scan.action = #selector(discover)
        rescan.target = self
        rescan.action = #selector(scanAgain)
        rescan.toolTip = "Search the selected saved folder for additional worktrees"
        roots.setAccessibilityLabel("Saved search roots")
        roots.widthAnchor.constraint(equalToConstant: 218).isActive = true
        rebuildRoots()
        let actions: [(NSButton, Selector)] = [
            (tabs, #selector(browse)), (plus, #selector(create)), (add, #selector(chooseFolders)),
             (saveAs, #selector(saveTabs)), (replace, #selector(updateSpace)),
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
        for (button, icon) in [(all, "folder"), (favorites, "star"), (recent, "clock"), (tabs, "rectangle.on.rectangle")] {
            button.target = self
            button.action = #selector(browse)
            button.image = NSImage(systemSymbolName: icon, accessibilityDescription: nil)
            button.imagePosition = .imageLeading
            button.alignment = .left
            button.isBordered = false
            button.wantsLayer = true
            button.layer?.cornerRadius = 6
            button.bezelStyle = .rounded
            button.heightAnchor.constraint(equalToConstant: 30).isActive = true
            button.setAccessibilityLabel(button.title)
        }
        let browseHeading = label("BROWSE", size: 11, weight: .semibold, color: .secondaryLabelColor)
        let groupHeading = label("REPO SPACES", size: 11, weight: .semibold, color: .secondaryLabelColor)
        let left = column([browseHeading, all, favorites, recent, tabs,
                           row([groupHeading, NSView(), plus]), list(spaces, "Repo Spaces"),
                           row([spaceUp, spaceDown, NSView()])])
        left.widthAnchor.constraint(equalToConstant: 180).isActive = true
        let center = column([row([scope, NSView(), roots, rescan, add]), feedback.view, repositories.view])
        editor = column([row([heading, NSView(), count]), name, list(members, "Ordered worktrees"),
                         row([up, down, NSView(), remove])])
        editor.widthAnchor.constraint(equalToConstant: 258).isActive = true
        let panes = row([left, center, editor])
        panes.spacing = 16
        panes.alignment = .top
        for pane in panes.arrangedSubviews {
            pane.heightAnchor.constraint(equalTo: panes.heightAnchor).isActive = true
        }
        let brand = label("Super Git", size: 18, weight: .bold)
        brand.setContentCompressionResistancePriority(.required, for: .horizontal)
        let top = row([brand, context, NSView(), modes])
        let footer = row([status, NSView(), replace, saveAs, cancel, apply])
        status.setContentHuggingPriority(.defaultLow, for: .horizontal)
        status.lineBreakMode = .byTruncatingTail
        let body = Surface(views: [top, panes, footer])
        body.orientation = .vertical
        body.alignment = .leading
        body.distribution = .fill
        body.spacing = 14
        body.edgeInsets = NSEdgeInsets(top: 14, left: 18, bottom: 14, right: 18)
        for view in body.arrangedSubviews {
            view.widthAnchor.constraint(equalTo: body.widthAnchor, constant: -36).isActive = true
        }
        // Keep one window and the live work view so opening the manager
        // cannot recreate the pinned editor, search or scroll position.
        window.contentView = body
        window.makeFirstResponder(repositories.search)
    }

    func restoreWork() {
        window.makeFirstResponder(nil)
        window.contentView = workView
        window.title = workTitle
    }

    @objc private func switchMode() {
        guard modes.selectedSegment == 0 else { return }
        modes.selectedSegment = 1
        guard !pending else {
            message("Save, apply or cancel the pending changes first.", warning: true)
            return
        }
        closed = true
        finish(false)
    }

    @objc private func browse(_ sender: NSButton) {
        if !pending {
            mode = .tabs
            paths = original
        }
        repositories.browse = sender === favorites ? .favorites :
            sender === recent ? .recent : sender === tabs ? .tabs : .all
        repositories.search.stringValue = ""
        feedback.hide()
        switch repositories.browse {
        case .favorites where state.favorites?.isEmpty != false:
            message("Use the star beside a main worktree in All Repositories to keep it here.")
        case .recent where repositories.recent.isEmpty:
            message("Open a log to add its worktree to Recent.")
        case .tabs where original.isEmpty:
            message("Open a worktree from All Repositories to start a tab.")
        default:
            message("Open a log or check worktrees to edit the ordered list.")
        }
        refresh()
    }

    private func favorite(_ entry: RepoEntry) {
        guard entry.main, !loading else { return }
        var next = state
        var saved = next.favorites ?? []
        if let i = saved.indexOfPath(entry.location.path) {
            saved.remove(at: i)
        } else {
            saved.append(entry.location.path)
        }
        next.favorites = saved.isEmpty ? nil : saved
        if persist(next, tabs: original) { message("Favorites saved for this profile.") }
        refresh()
    }

    func load() {
        let roots = original + state.spaces.flatMap(\.paths)
        read(roots, adding: false)
    }

    @objc private func chooseFolders() {
        guard Trial.demoRoot == nil, !loading else { return }
        let dialog = NSOpenPanel()
        dialog.resolvesAliases = false
        dialog.canChooseDirectories = true
        dialog.canChooseFiles = false
        dialog.allowsMultipleSelection = true
        dialog.prompt = "Add Folders"
        dialog.message = "Choose worktrees to register directly, or parent folders to search for repositories. Search results require your approval."
        dialog.beginSheetModal(for: window) { [weak self] response in
            if response == .OK { self?.addFolders(dialog.urls.map(\.path)) }
        }
    }

    private func rebuildRoots() {
        let saved = state.scanRoots ?? []
        let previous = roots.indexOfSelectedItem
        roots.removeAllItems()
        roots.addItem(withTitle: "All search roots (\(saved.count))")
        for root in saved {
            let folder = URL(fileURLWithPath: root.path).lastPathComponent
            let item = NSMenuItem(title: folder + "   ·   " + root.path, action: nil, keyEquivalent: "")
            item.toolTip = root.path
            roots.menu?.addItem(item)
        }
        roots.selectItem(at: (0...saved.count).contains(previous) ? previous : 0)
        roots.toolTip = saved.map(\.path).joined(separator: "\n")
        roots.isHidden = saved.isEmpty || Trial.demoRoot != nil
        rescan.isHidden = roots.isHidden
    }

    @objc private func discover() {
        var requested = [ScanRoot]()
        for root in feedback.results.compactMap(\.searchRoot) where !requested.contains(root) {
            requested.append(root)
        }
        showDiscovery(requested)
    }

    @objc private func scanAgain() {
        let saved = state.scanRoots ?? []
        let i = roots.indexOfSelectedItem - 1
        if i == -1 { showDiscovery(saved) }
        else if saved.indices.contains(i) { showDiscovery([saved[i]]) }
    }

    private func showDiscovery(_ requested: [ScanRoot]) {
        guard !loading, !closed, discovery == nil, !requested.isEmpty, Trial.demoRoot == nil else { return }
        guard requested.count <= RepoManagerState.limit else {
            message("Choose up to 32 search folders at a time.", warning: true)
            settled()
            return
        }
        let panel = DiscoveryPanel(window: window, roots: requested, state: state, known: known)
        discovery = panel
        panel.settled = { [weak self] in self?.settled() }
        panel.onFinish = { [weak self, weak panel] updated, reveal in
            guard let self, let panel, panel === self.discovery else { return }
            if let updated {
                // Registering folders cannot apply pending edits to tabs or
                // spaces. Only the separately reviewed catalog is published.
                try self.store(updated, self.original)
                let added = updated.entries.count - self.state.entries.count
                self.state = updated
                self.rebuildRoots()
                self.feedback.hide()
                self.repositories.browse = .all
                self.repositories.search.stringValue = ""
                self.message("Registered \(added) worktrees. Search roots saved. Tabs and work target unchanged.")
            }
            panel.restoreManager()
            self.discovery = nil
            self.refresh(reveal: reveal)
            self.window.makeFirstResponder(self.repositories.search)
            self.settled()
        }
        panel.start()
    }

    func addFolders(_ paths: [String]) { read(paths, adding: true) }

    private func read(_ roots: [String], adding: Bool) {
        guard !loading, !closed else { return }
        loading = true
        if adding { feedback.hide() }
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
                    if adding {
                        self.repositories.browse = .all
                        self.repositories.search.stringValue = ""
                        self.feedback.show(catalog.results)
                        if catalog.results.contains(where: { $0.searchRoot != nil }) {
                            self.message("Choose Find Repositories to review worktrees inside the selected folders.")
                        } else {
                            self.message(catalog.refused > 0 ? "Check the folder results and choose again." :
                                "Open a log or check worktrees to edit the ordered list.", warning: catalog.refused > 0)
                        }
                    } else if catalog.refused > 0 || missing > 0 {
                        self.message("Some worktrees are unavailable. Their saved paths are kept.", warning: true)
                    } else {
                        self.message(next.entries.isEmpty ? "Choose Add Folders to register a Git working folder." :
                            "Double-click to open a log. Press Space to select a worktree.")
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
        repositories.spaces = state.spaces
        repositories.favorites = state.favorites ?? []
        repositories.openTabs = original
        repositories.allowsOpening = mode == .tabs
        repositories.display(state.entries, checked: paths, reveal: reveal)
        refreshing = false
        controls()
    }

    private func controls() {
        let i = selectedSpace
        let row = members.selectedRow
        let unlocked = !loading && !closed
        let browsing = repositories.browse
        let choices: [(NSButton, RepositoryBrowse, String, Int)] = [
            (all, .all, "All Repositories", Set(state.entries.map {
                $0.location.family.isEmpty ? $0.location.path : $0.location.family
            }).count),
            (favorites, .favorites, "Favorites", state.favorites?.count ?? 0),
            (recent, .recent, "Recent", repositories.recent.count),
            (tabs, .tabs, "Open Tabs", original.count),
        ]
        for (button, key, title, total) in choices {
            button.title = "  \(title)   \(total)"
            button.layer?.backgroundColor = key == browsing ?
                NSColor.controlAccentColor.withAlphaComponent(0.20).cgColor : nil
            button.contentTintColor = key == browsing ? .controlAccentColor : .labelColor
            button.isEnabled = unlocked
            if key == browsing { scope.stringValue = title }
        }
        let modified = state.current.map { !original.samePaths($0.paths) } ?? false
        if let i, browsing == .all { scope.stringValue = "Edit “" + state.spaces[i].name + "”" }
        context.stringValue = "  /  " + (state.current?.name ?? "Open Tabs") + (modified ? "  ·  Temporary changes" : "")
        context.toolTip = context.stringValue
        modes.isEnabled = unlocked
        editor.isHidden = mode == .tabs && !pending && browsing != .tabs
        spaces.isEnabled = unlocked && !pending
        plus.isEnabled = unlocked && !pending
        spaceUp.isEnabled = unlocked && (i ?? 0) > 0
        spaceDown.isEnabled = unlocked && (i ?? state.spaces.count) + 1 < state.spaces.count
        up.isEnabled = unlocked && row > 0
        down.isEnabled = unlocked && row >= 0 && row + 1 < paths.count
        remove.isEnabled = unlocked && paths.indices.contains(row)
        remove.title = mode == .tabs ? "Close Tab" : "Remove from Space"
        roots.isEnabled = unlocked
        rescan.isEnabled = unlocked
        add.isEnabled = unlocked
        saveAs.isEnabled = unlocked && mode == .tabs && !paths.isEmpty
        replace.isHidden = state.current == nil || mode != .tabs
        saveAs.isHidden = mode != .tabs
        replace.isEnabled = unlocked && mode == .tabs && !paths.isEmpty &&
            state.current?.paths.samePaths(paths) == false
        repositories.table.isEnabled = unlocked
        count.stringValue = "\(paths.count) / \(RepoManagerState.limit)"
        name.isHidden = mode != .create
        apply.isHidden = mode == .tabs && !pending && browsing != .tabs
        let title = name.stringValue.trimmingCharacters(in: .whitespacesAndNewlines)
        let validName = !title.isEmpty && title.count <= 64 &&
            !state.spaces.contains { $0.name.localizedCaseInsensitiveCompare(title) == .orderedSame }
        cancel.title = mode == .tabs && !pending ? "Done" : "Cancel"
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

    @objc private func create() { beginCreation([]) }
    @objc private func saveTabs() { beginCreation(paths) }
    private func beginCreation(_ initial: [String]) {
        mode = .create
        repositories.browse = .all
        feedback.hide()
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
        repositories.browse = .all
        repositories.search.stringValue = ""
        feedback.hide()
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
