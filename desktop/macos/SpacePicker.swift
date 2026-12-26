import AppKit

private final class SpaceTable: NSTableView {
    override func keyDown(with event: NSEvent) {
        guard event.charactersIgnoringModifiers == " ", selectedRow >= 0 else {
            super.keyDown(with: event)
            return
        }
        let row = view(atColumn: 0, row: selectedRow, makeIfNecessary: true) as? NSStackView
        (row?.arrangedSubviews.first as? NSButton)?.performClick(nil)
    }
}

@MainActor
final class SpacePicker: NSObject, NSTableViewDataSource, NSTableViewDelegate {
    private struct Choice {
        let path: String
        let repository: String
        let branch: String

        var folder: String { (path as NSString).lastPathComponent }
    }

    let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 680, height: 500),
                          styleMask: [.titled], backing: .buffered, defer: false)
    let search = NSSearchField()
    let table: NSTableView = SpaceTable()
    let apply = NSButton(title: "Apply Tabs", target: nil, action: nil)
    let cancel = NSButton(title: "Cancel", target: nil, action: nil)
    private let add = NSButton(title: "Add Folders…", target: nil, action: nil)
    private let count = label("", size: 12, weight: .medium)
    private let status = label("", size: 12, color: .secondaryLabelColor)
    private let onCancel: () -> Void
    private let onApply: ([String]) -> Void
    var onFoldersLoaded: (() -> Void)?
    private var choices = [Choice]()
    private var rows = [Choice]()
    private var tabs = [String]()
    private var closed = false

    init(places: [Location], current: [Worktree], currentFamily: String?, selected: [String],
         onCancel: @escaping () -> Void, onApply: @escaping ([String]) -> Void) {
        self.onCancel = onCancel
        self.onApply = onApply
        super.init()

        // A saved shortcut can be offline. Keep it removable without opening it.
        for path in selected.prefix(4) where position(path) == nil {
            tabs.append(path)
            choices.append(Choice(path: path, repository: "Saved shortcut", branch: "Not verified"))
        }
        for place in places {
            include(Choice(path: place.path, repository: place.name, branch: place.branch))
        }
        if let family = currentFamily {
            let name = places.first { $0.family == family }?.name ?? "Current repository"
            include(current, name: name)
        }
        configureWindow()
        refresh()
    }

    private func configureWindow() {
        window.title = "Repo Space"
        window.isReleasedWhenClosed = false
        window.isRestorable = false
        let title = label("Repo Space", size: 20, weight: .semibold)
        let hint = label("Choose up to four tabs. The work target and the log you’re reading stay in place.")
        search.placeholderString = "Filter by repository, worktree or branch"
        search.setAccessibilityLabel("Filter available worktrees")
        search.sendsSearchStringImmediately = true
        search.setContentHuggingPriority(.defaultLow, for: .horizontal)
        search.target = self
        search.action = #selector(refresh)
        add.isHidden = Trial.demoRoot != nil
        add.target = self
        add.action = #selector(chooseFolders)
        cancel.target = self
        cancel.action = #selector(cancelled)
        cancel.keyEquivalent = "\u{1b}"
        apply.target = self
        apply.action = #selector(applied)
        count.setContentHuggingPriority(.defaultLow, for: .horizontal)

        let list = NSScrollView()
        list.hasVerticalScroller = true
        list.autohidesScrollers = true
        list.borderType = .bezelBorder
        list.setContentHuggingPriority(.defaultLow, for: .vertical)
        table.headerView = nil
        let column = NSTableColumn(identifier: NSUserInterfaceItemIdentifier("Worktree"))
        column.resizingMask = .autoresizingMask
        table.addTableColumn(column)
        table.columnAutoresizingStyle = .uniformColumnAutoresizingStyle
        table.usesAlternatingRowBackgroundColors = true
        table.rowHeight = 46
        table.setAccessibilityLabel("Repo Space tabs")
        table.delegate = self
        table.dataSource = self
        list.documentView = table

        let filters = NSStackView(views: [search, add])
        let footer = NSStackView(views: [count, cancel, apply])
        filters.distribution = .fill
        footer.distribution = .fill
        let content = Surface()
        content.orientation = .vertical
        content.alignment = .leading
        content.distribution = .fill
        content.spacing = 10
        content.edgeInsets = NSEdgeInsets(top: 18, left: 20, bottom: 16, right: 20)
        for item in [title, hint, filters, list, status, footer] {
            content.addArrangedSubview(item)
            item.widthAnchor.constraint(equalTo: content.widthAnchor, constant: -40).isActive = true
        }
        window.contentView = content
        window.setContentSize(NSSize(width: 680, height: 500))
        window.initialFirstResponder = search
    }

    private func position(_ path: String) -> Int? {
        tabs.firstIndex { $0.utf8.elementsEqual(path.utf8) }
    }

    private func include(_ item: Choice) {
        if let index = choices.firstIndex(where: { $0.path.utf8.elementsEqual(item.path.utf8) }) {
            choices[index] = item
        } else {
            choices.append(item)
        }
    }

    private func include(_ trees: [Worktree], name: String) {
        for tree in trees where !tree.bare {
            include(Choice(path: tree.path, repository: name, branch: tree.branch ?? "Detached HEAD"))
        }
    }

    @objc private func chooseFolders() {
        let panel = NSOpenPanel()
        panel.canChooseDirectories = true
        panel.canChooseFiles = false
        panel.allowsMultipleSelection = true
        panel.prompt = "List Worktrees"
        panel.beginSheetModal(for: window) { [weak self] response in
            if response == .OK { self?.addFolders(panel.urls.map(\.path)) }
        }
    }

    func addFolders(_ paths: [String]) {
        guard !paths.isEmpty, add.isEnabled, !closed else { return }
        add.isEnabled = false
        refresh()
        // Only query roots chosen in the panel. Git supplies their linked trees.
        DispatchQueue.global(qos: .userInitiated).async { [weak self] in
            let pages = paths.compactMap { path -> Page? in
                var request = Request(path: path)
                request.metadataOnly = true
                return try? request.read()
            }
            DispatchQueue.main.async { [weak self] in
                guard let self, !self.closed else { return }
                for page in pages { self.include(page.worktrees, name: page.name) }
                self.add.isEnabled = true
                self.search.stringValue = ""
                self.refresh()
                if pages.count < paths.count {
                    self.status.stringValue = "Some folders could not be read. Choose a working checkout and try again."
                }
                self.onFoldersLoaded?()
            }
        }
    }

    @objc private func refresh() {
        let query = search.stringValue.trimmingCharacters(in: .whitespacesAndNewlines)
        rows = choices.filter { item in
            query.isEmpty || [item.folder, item.repository, item.branch].contains {
                $0.localizedCaseInsensitiveContains(query)
            }
        }
        count.stringValue = "\(tabs.count) of 4 tabs selected"
        apply.isEnabled = !tabs.isEmpty && add.isEnabled
        if !add.isEnabled {
            status.stringValue = "Reading worktree lists…"
        } else if rows.isEmpty {
            status.stringValue = query.isEmpty ? "Add a folder to see its worktrees." : "No matching worktrees."
        } else if tabs.count == 4 {
            status.stringValue = "Uncheck a tab to make room for another worktree."
        } else {
            status.stringValue = "New tabs follow selection order. Press Space to toggle a worktree."
        }
        table.reloadData()
    }

    @objc private func toggle(_ sender: NSButton) {
        guard rows.indices.contains(sender.tag) else { return }
        let path = rows[sender.tag].path
        if let index = position(path) {
            tabs.remove(at: index)
        } else if tabs.count < 4 {
            tabs.append(path)
        }
        refresh()
    }

    @objc private func applied() {
        guard apply.isEnabled, !closed else { return }
        closed = true
        onApply(tabs)
    }

    @objc private func cancelled() {
        guard !closed else { return }
        closed = true
        onCancel()
    }

    func numberOfRows(in tableView: NSTableView) -> Int { rows.count }

    func tableView(_ tableView: NSTableView, viewFor column: NSTableColumn?, row: Int) -> NSView? {
        let item = rows[row]
        let index = position(item.path)
        let box = NSButton(checkboxWithTitle: "", target: self, action: #selector(toggle(_:)))
        box.tag = row
        box.state = index == nil ? .off : .on
        box.isEnabled = index != nil || tabs.count < 4
        box.setAccessibilityLabel("\(item.folder), \(item.repository), \(item.branch)")
        let name = label(item.folder, size: 14, weight: .medium)
        let detail = label("\(item.repository)    ·    \(item.branch)", size: 12, color: .secondaryLabelColor)
        let labels = NSStackView(views: [name, detail])
        labels.orientation = .vertical
        labels.alignment = .leading
        labels.spacing = 2
        let badge = label(index.map { "Tab \($0 + 1)" } ?? "", size: 12, weight: .semibold, color: .systemBlue)
        let cell = NSStackView(views: [box, labels, NSView(), badge])
        cell.distribution = .fill
        cell.edgeInsets = NSEdgeInsets(top: 0, left: 8, bottom: 0, right: 12)
        cell.toolTip = item.path
        return cell
    }
}
