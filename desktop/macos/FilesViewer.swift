import AppKit

private final class FilesTable: NSTableView {
    var invoke: () -> Void = {}

    override func keyDown(with event: NSEvent) {
        if (event.keyCode == 36 || event.keyCode == 76),
           event.modifierFlags.intersection([.command, .control, .option, .shift]).isEmpty {
            if isEnabled { invoke() }
        } else {
            super.keyDown(with: event)
        }
    }
}

// Files has no draft, work target or session bindings. Opening a path only
// reads objects reachable from the frozen source supplied by Work.
@MainActor
final class FilesViewer: NSObject, NSWindowDelegate, NSTableViewDelegate, NSTableViewDataSource {
    let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 1110, height: 720),
                          styleMask: [.titled, .closable, .resizable, .miniaturizable], backing: .buffered, defer: false)
    let tree: NSTableView = FilesTable()
    let history: NSTableView = FilesTable()
    let up = NSButton(title: "Up", target: nil, action: nil)
    let show = NSButton(title: "Open", target: nil, action: nil)
    let changes = NSButton(title: "History", target: nil, action: nil)
    let diff = NSButton(title: "Show Diff", target: nil, action: nil)
    let preview = NSTextView()
    let heading = label("", size: 14, weight: .semibold)
    let status = label("")
    let fromHead: Bool
    private(set) var query: RefQuery
    private(set) var rows = [FilesEntry]()
    private(set) var revisions = [FilesChange]()
    var closed: () -> Void = {}
    var settled: () -> Void = {}
    var pending: Bool { active != nil }
    var selection: FilesEntry? { rows.indices.contains(tree.selectedRow) ? rows[tree.selectedRow] : nil }
    var directory: String { trail.last?.label ?? "" }

    private let catalog: () -> RepoManagerState?
    private let access: FilesAccess
    private let offscreen: Bool
    private let path = NSPopUpButton()
    private let filter = NSSearchField()
    private let stop = NSButton(title: "Stop", target: nil, action: nil)
    private let counts = label("", size: 12, color: .secondaryLabelColor)
    private let title = label("", weight: .semibold)
    private let subtitle = label("", size: 12, color: .secondaryLabelColor)
    private let historyPane = NSStackView()
    private let historyTitle = label("", weight: .semibold)
    private var active: ScanControl?
    private var entries = [FilesEntry]()
    private var limited = false
    private var trail = [(token: String, label: String)]()

    init(query: RefQuery, fromHead: Bool, catalog: @escaping () -> RepoManagerState?, offscreen: Bool) {
        self.query = query
        self.fromHead = fromHead
        self.catalog = catalog
        access = FilesAccess(query.checkout, catalog: catalog())
        self.offscreen = offscreen
        super.init()
        window.isReleasedWhenClosed = false
        window.isRestorable = false
        window.delegate = self
        window.title = "Files  ·  " + query.checkout.folder + "  ·  " + String((query.selection ?? "").prefix(12))
        window.contentMinSize = NSSize(width: 900, height: 540)
        layout()
        window.initialFirstResponder = tree
    }

    func present() {
        if !offscreen {
            window.center()
            window.makeKeyAndOrderFront(nil)
        }
        read(.tree, token: "")
    }

    func windowWillClose(_ notification: Notification) {
        active?.cancel()
        active = nil
        closed()
    }

    @objc private func dismiss() { window.close() }

    @objc private func cancel() {
        guard let active else { return }
        active.cancel()
        self.active = nil
        message("Read stopped. The selected snapshot has not changed.")
        controls()
        settled()
    }

    private func message(_ text: String, warning: Bool = false) {
        status.stringValue = text
        status.toolTip = text
        status.textColor = warning ? .systemOrange : .secondaryLabelColor
    }

    private func controls() {
        for control: NSControl in [tree, history, path, filter] { control.isEnabled = !pending }
        stop.isEnabled = pending
        up.isEnabled = !pending && trail.count > 1
        show.isEnabled = !pending && selection != nil
        show.title = selection?.kind == "tree" ? "Open Folder" : "Preview"
        changes.isEnabled = !pending && !trail.isEmpty
        changes.title = selection == nil || selection?.kind == "tree" ? "Folder History" : "File History"
        diff.isEnabled = !pending && revisions.indices.contains(history.selectedRow)
    }

    @objc private func openEntry() {
        guard show.isEnabled, let item = selection else { return }
        read(item.kind == "tree" ? .tree : .blob, token: item.token)
    }

    @objc private func goUp() {
        if up.isEnabled { read(.tree, token: trail[trail.count - 2].token) }
    }

    @objc private func goToFolder() {
        let index = path.indexOfSelectedItem
        guard !pending, trail.indices.contains(index), index != trail.count - 1 else { return }
        // Keep the breadcrumb on the visible tree until the next tree arrives.
        path.selectItem(at: trail.count - 1)
        read(.tree, token: trail[index].token)
    }

    @objc private func readHistory() {
        guard changes.isEnabled, let folder = trail.last else { return }
        read(.history, token: selection?.token ?? folder.token)
    }

    @objc private func readDiff() {
        guard diff.isEnabled, let folder = trail.last, revisions.indices.contains(history.selectedRow) else { return }
        read(.diff, token: selection?.token ?? folder.token, change: revisions[history.selectedRow])
    }

    private func read(_ action: FilesRequest.Action, token: String, change: FilesChange? = nil) {
        guard !pending else { return }
        let state = catalog()
        let source = query
        let head = fromHead
        let control = ScanControl()
        active = control
        controls()
        message("Reading local Git objects…")
        let binding = access
        DispatchQueue.global(qos: .userInitiated).async { [weak self] in
            let result = Result {
                guard FilesAccess(source.checkout, catalog: state) == binding else { throw FamilySnapshot.changed }
                return try FilesRequest.read(source, fromHead: head, action: action, token: token, change: change,
                                             catalog: state, control: control)
            }
            DispatchQueue.main.async { [weak self] in
                guard let self, self.active === control else { return }
                self.active = nil
                do {
                    if let reason = control.reason { throw ReaderError(message: reason + ". Try a smaller folder.") }
                    guard FilesAccess(source.checkout, catalog: self.catalog()) == binding else { throw FamilySnapshot.changed }
                    let (verified, reply) = try result.get()
                    self.query = verified
                    self.display(reply, action: action, change: change)
                } catch {
                    self.message("Cannot read Files. " + error.localizedDescription, warning: true)
                }
                self.controls()
                self.settled()
            }
        }
    }

    private func display(_ reply: FilesResult, action: FilesRequest.Action, change: FilesChange?) {
        let note: String
        switch action {
        case .tree:
            let earlier = trail.firstIndex { $0.token == reply.token }
            let previous = earlier.flatMap { $0 + 1 < trail.count ? trail[$0 + 1].token : nil }
            if let earlier { trail.removeSubrange(earlier...) }
            trail.append((reply.token, reply.label))
            path.removeAllItems()
            for folder in trail { path.addItem(withTitle: folder.token.isEmpty ? "Repository root" : "/" + folder.label) }
            path.selectItem(at: trail.count - 1)
            path.toolTip = directory
            entries = reply.entries
            limited = reply.partial
            counts.toolTip = reply.notice
            filter.stringValue = ""
            filterList()
            if let row = rows.firstIndex(where: { $0.token == previous }) {
                tree.selectRowIndexes(IndexSet(integer: row), byExtendingSelection: false)
                tree.scrollRowToVisible(row)
            }
            window.makeFirstResponder(tree)
            note = "Select a path for history. Press Return to open a folder or preview a file."
        case .blob:
            setPreview(reply.text, title: "Snapshot    ·    " + reply.label,
                       subtitle: (selection?.kind == "symlink" ? "Symlink target only    ·    " : "") +
                        (selection?.oid ?? "") + (reply.size.map { "    ·    \($0) bytes" } ?? ""))
            note = "Showing committed content from this snapshot."
        case .history:
            clearHistory()
            revisions = reply.history
            history.reloadData()
            historyTitle.stringValue = (reply.partial ? "Partial history" : "History") +
                "   ·   " + (reply.token.isEmpty ? "Repository root" : reply.label) + "   ·   \(revisions.count)"
            historyTitle.toolTip = historyTitle.stringValue + "\n" + (reply.notice ?? "")
            historyPane.isHidden = false
            if !revisions.isEmpty {
                history.selectRowIndexes(IndexSet(integer: 0), byExtendingSelection: false)
                history.scrollRowToVisible(0)
                window.makeFirstResponder(history)
            }
            note = revisions.isEmpty ? "No matching changes." : "One comparison per parent. Select a row and press Return for its diff."
        case .diff:
            guard let change else { return }
            setPreview(reply.text, title: "Diff    ·    " + change.path, subtitle: change.comparison)
            note = "Parent → commit. The file tree stays on the original snapshot."
        }
        message(reply.notice ?? note, warning: reply.partial)
    }

    private func setPreview(_ text: String?, title: String, subtitle: String) {
        self.title.stringValue = title
        self.title.toolTip = title
        self.subtitle.stringValue = subtitle
        self.subtitle.toolTip = subtitle
        preview.string = text ?? ""
        preview.scrollRangeToVisible(NSRange(location: 0, length: 0))
    }

    // A merge may not change this path against every parent. A position
    // in the filtered history is never evidence of Git's parent order.
    private func parentCaption(at row: Int) -> String {
        let item = revisions[row]
        guard let parent = item.parent else { return "Root" }
        let short = String(parent.prefix(10))
        guard let number = item.parentNumber, let count = item.parentCount, count > 1,
              revisions.contains(where: { $0.revision == item.revision && $0.parent != parent }) else { return short }
        return "\(number)/\(count)  " + short
    }

    private func clearHistory() {
        revisions = []
        history.deselectAll(nil)
        history.reloadData()
        historyPane.isHidden = true
        setPreview(nil, title: "Snapshot preview", subtitle: "Select a file, then choose Preview or press Return.")
    }

    @objc private func filterList() {
        guard !pending else { return }
        tree.deselectAll(nil)
        rows = filter.stringValue.isEmpty ? entries : entries.filter { $0.name.localizedCaseInsensitiveContains(filter.stringValue) }
        counts.stringValue = "\(rows.count) of \(entries.count)" + (limited ? " shown · Partial" : "")
        tree.reloadData()
        clearHistory()
        controls()
    }

    func numberOfRows(in tableView: NSTableView) -> Int { tableView === tree ? rows.count : revisions.count }

    func tableViewSelectionDidChange(_ notification: Notification) {
        if notification.object as? NSTableView === tree {
            clearHistory()
            message("Return opens the selection. History reads the selected path at this commit.")
        } else if revisions.indices.contains(history.selectedRow) {
            let item = revisions[history.selectedRow]
            setPreview(nil, title: "Compare    ·    " + item.path, subtitle: item.comparison)
        }
        controls()
    }

    func tableView(_ tableView: NSTableView, viewFor column: NSTableColumn?, row: Int) -> NSView? {
        if tableView === tree {
            let item = rows[row]
            let cell = column?.title == "Type" ? label(item.type, size: 12, color: .secondaryLabelColor)
                : label(item.name, weight: item.kind == "tree" ? .semibold : .regular)
            cell.toolTip = item.name + "\n" + item.mode + "    " + item.oid + "\nPath bytes    " + item.token
            return cell
        }
        let item = revisions[row]
        let text: String
        switch column?.title {
        case "Commit": text = String(item.revision.prefix(10))
        case "Parent": text = parentCaption(at: row)
        case "Change": text = item.status
        default: text = item.subject
        }
        let cell = label(text, size: 12)
        if column?.title == "Commit" || column?.title == "Parent" {
            cell.font = .monospacedSystemFont(ofSize: 12, weight: .regular)
        }
        cell.toolTip = [item.subject, item.path, item.comparison].joined(separator: "\n")
        return cell
    }
}

private extension FilesViewer {
    func layout() {
        let close = NSButton(title: "Close", target: self, action: #selector(dismiss))
        close.keyEquivalent = "\u{1b}"
        let snapshot = label(query.selection ?? "")
        snapshot.font = .monospacedSystemFont(ofSize: 13, weight: .medium)
        snapshot.setContentCompressionResistancePriority(.required, for: .horizontal)
        heading.stringValue = fromHead ? "Checkout HEAD" : "Selected commit    ·    " + query.scope.title + " log"
        let source = label(query.checkout.title, weight: .medium)
        let checkout = label(query.path, size: 12, color: .secondaryLabelColor)
        let identity = label(query.checkout.shortIdentity, size: 12, color: .secondaryLabelColor)
        for field in [snapshot, heading, checkout, source, identity] {
            field.toolTip = field.stringValue
            field.isSelectable = true
        }
        let header = line([label("Files", size: 22, weight: .semibold), heading, snapshot, NSView(),
                           label("READ ONLY", size: 11, weight: .bold, color: .systemTeal)])
        let location = line([source, identity, checkout])
        source.setContentCompressionResistancePriority(.defaultHigh, for: .horizontal)
        identity.setContentCompressionResistancePriority(.defaultHigh, for: .horizontal)
        checkout.setContentHuggingPriority(.defaultLow, for: .horizontal)
        checkout.widthAnchor.constraint(greaterThanOrEqualToConstant: 160).isActive = true
        path.setAccessibilityLabel("Go to an ancestor folder")
        path.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        path.setContentHuggingPriority(.defaultLow, for: .horizontal)
        path.widthAnchor.constraint(greaterThanOrEqualToConstant: 160).isActive = true
        up.keyEquivalent = String(UnicodeScalar(NSUpArrowFunctionKey)!)
        up.keyEquivalentModifierMask = .command
        filter.placeholderString = "Filter this folder"
        filter.setAccessibilityLabel("Filter this folder")
        filter.sendsSearchStringImmediately = true
        filter.setContentHuggingPriority(.defaultLow, for: .horizontal)
        for (control, selector): (NSControl, Selector) in [
            (up, #selector(goUp)), (path, #selector(goToFolder)), (filter, #selector(filterList)),
            (show, #selector(openEntry)), (changes, #selector(readHistory)), (diff, #selector(readDiff)),
            (stop, #selector(cancel)),
        ] {
            control.target = self
            control.action = selector
        }
        tree.doubleAction = #selector(openEntry)
        history.doubleAction = #selector(readDiff)
        (tree as? FilesTable)?.invoke = { [weak self] in self?.openEntry() }
        (history as? FilesTable)?.invoke = { [weak self] in self?.readDiff() }
        let fileList = tableScroll(tree, name: "Committed paths", columns: [("Name", 205), ("Type", 84)])
        let left = NSStackView()
        column(left, parts: [line([up, path]), line([filter, counts]), fileList, line([show, changes, NSView()])])
        let revisions = tableScroll(history, name: "History by parent",
                                    columns: [("Subject", 224), ("Change", 64), ("Parent", 136), ("Commit", 94)])
        revisions.heightAnchor.constraint(equalToConstant: 144).isActive = true
        historyTitle.setContentHuggingPriority(.defaultLow, for: .horizontal)
        column(historyPane, parts: [line([historyTitle, diff]), revisions])
        historyPane.isHidden = true

        let text = NSScrollView()
        text.borderType = .bezelBorder
        text.hasVerticalScroller = true
        text.autohidesScrollers = true
        preview.isEditable = false
        preview.isSelectable = true
        preview.isRichText = false
        preview.isVerticallyResizable = true
        preview.isHorizontallyResizable = false
        preview.autoresizingMask = [.width]
        preview.textContainer?.widthTracksTextView = true
        preview.textContainerInset = NSSize(width: 8, height: 9)
        preview.font = .monospacedSystemFont(ofSize: 12, weight: .regular)
        preview.setAccessibilityLabel("Committed file or parent diff")
        text.documentView = preview
        text.setContentHuggingPriority(.defaultLow, for: .vertical)
        title.isSelectable = true
        subtitle.isSelectable = true
        let right = NSStackView()
        column(right, parts: [historyPane, title, subtitle, text])
        let body = line([left, right])
        left.widthAnchor.constraint(equalTo: body.widthAnchor, multiplier: 0.34).isActive = true
        right.widthAnchor.constraint(equalTo: body.widthAnchor, multiplier: 0.66, constant: -10).isActive = true
        left.heightAnchor.constraint(equalTo: body.heightAnchor).isActive = true
        right.heightAnchor.constraint(equalTo: body.heightAnchor).isActive = true
        status.isSelectable = true
        status.setContentHuggingPriority(.defaultLow, for: .horizontal)
        let content = Surface()
        content.edgeInsets = NSEdgeInsets(top: 16, left: 18, bottom: 14, right: 18)
        column(content, parts: [header, location, body, line([status, stop, close])], inset: 36)
        for button in [up, show, changes, diff, stop, close] {
            button.setContentHuggingPriority(.required, for: .horizontal)
            button.setContentCompressionResistancePriority(.required, for: .horizontal)
        }
        window.contentView = content
        window.setContentSize(NSSize(width: 1110, height: 720))
        clearHistory()
        controls()
    }

    func line(_ parts: [NSView]) -> NSStackView {
        let stack = NSStackView(views: parts)
        stack.orientation = .horizontal
        stack.distribution = .fill
        stack.alignment = .centerY
        stack.spacing = 10
        return stack
    }

    func column(_ stack: NSStackView, parts: [NSView], inset: CGFloat = 0) {
        stack.orientation = .vertical
        stack.distribution = .fill
        stack.alignment = .leading
        stack.spacing = 10
        stack.detachesHiddenViews = true
        for part in parts {
            stack.addArrangedSubview(part)
            part.widthAnchor.constraint(equalTo: stack.widthAnchor, constant: -inset).isActive = true
        }
    }

    func tableScroll(_ table: NSTableView, name: String, columns: [(String, CGFloat)]) -> NSScrollView {
        table.target = self
        table.dataSource = self
        table.delegate = self
        table.setAccessibilityLabel(name)
        table.rowHeight = 26
        table.allowsColumnReordering = false
        table.usesAlternatingRowBackgroundColors = true
        table.columnAutoresizingStyle = .firstColumnOnlyAutoresizingStyle
        for (index, pair) in columns.enumerated() {
            let item = NSTableColumn(identifier: NSUserInterfaceItemIdentifier(pair.0))
            item.title = pair.0
            item.width = pair.1
            item.minWidth = index == 0 ? 96 : pair.1
            item.resizingMask = index == 0 ? .autoresizingMask : []
            table.addTableColumn(item)
        }
        let scroll = NSScrollView()
        scroll.documentView = table
        scroll.hasVerticalScroller = true
        scroll.autohidesScrollers = true
        scroll.borderType = .bezelBorder
        scroll.setContentHuggingPriority(.defaultLow, for: .vertical)
        return scroll
    }
}
