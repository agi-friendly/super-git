import AppKit

// Only the Work log participates in the standard Copy responder chain.
// In particular, the text editor and search field keep their own commands.
final class LogTableView: CommitList {
    var copyRows: () -> Void = {}
    var context: () -> NSMenu? = { nil }
    weak var history: HistoryTable?

    private var rangeAnchor: Int?

    override func mouseDown(with event: NSEvent) {
        let modifiers = event.modifierFlags.intersection([.command, .control, .option, .shift])
        let index = row(at: convert(event.locationInWindow, from: nil))
        guard event.clickCount == 1, index >= 0, isEnabled,
              modifiers == .command || modifiers == .shift || modifiers == [.command, .shift] else {
            rangeAnchor = nil
            super.mouseDown(with: event)
            return
        }
        // Apply a modified click in one selection change. Passing through
        // a single-row intermediate state would replace the saved cursor.
        window?.makeFirstResponder(self)
        if modifiers.contains(.shift) {
            let anchor = rangeAnchor.flatMap { selectedRowIndexes.contains($0) ? $0 : nil }
                ?? (selectedRow >= 0 ? selectedRow : index)
            rangeAnchor = anchor
            let range = min(anchor, index)...max(anchor, index)
            selectRowIndexes(IndexSet(integersIn: range), byExtendingSelection: modifiers.contains(.command))
        } else {
            rangeAnchor = index
            if selectedRowIndexes.contains(index) { deselectRow(index) }
            else { selectRowIndexes([index], byExtendingSelection: true) }
        }
        scrollRowToVisible(index)
    }

    override func keyDown(with event: NSEvent) {
        rangeAnchor = nil
        guard acceptsNavigation, window?.firstResponder === self, let history else {
            super.keyDown(with: event)
            return
        }
        if jump(with: event) { return }
        let modifiers = event.modifierFlags.intersection([.command, .control, .option, .shift])
        let down = event.keyCode == 125
        // A single Down at the boundary means “read the next commit”, even
        // when the wheel has already started fetching that page.
        if down, modifiers.isEmpty, numberOfSelectedRows == 1, selectedRow == numberOfRows - 1 {
            if !history.onNearEnd(true) { super.keyDown(with: event) }
            return
        }
        super.keyDown(with: event)
        if (down || event.keyCode == 121), modifiers.isEmpty || modifiers == .shift {
            history.pageIfNearEnd()
        }
    }

    override func deselectAll(_ sender: Any?) {
        rangeAnchor = nil
        super.deselectAll(sender)
    }

    @objc func copy(_ sender: Any?) {
        guard window?.firstResponder === self else { return }
        copyRows()
    }

    override func performKeyEquivalent(with event: NSEvent) -> Bool {
        if jump(with: event) { return true }
        let modifiers = event.modifierFlags.intersection([.command, .control, .option, .shift])
        guard modifiers == .command, event.charactersIgnoringModifiers == "c" else {
            return super.performKeyEquivalent(with: event)
        }
        guard window?.firstResponder === self else { return false }
        copy(nil)
        return true
    }

    override func menu(for event: NSEvent) -> NSMenu? {
        let index = row(at: convert(event.locationInWindow, from: nil))
        guard index >= 0, isEnabled else { return nil }
        if !selectedRowIndexes.contains(index) {
            selectRowIndexes(IndexSet(integer: index), byExtendingSelection: false)
        }
        window?.makeFirstResponder(self)
        return context()
    }
}

@MainActor
final class LogCopy: NSObject, NSMenuDelegate {
    enum Action: String {
        case rows, sha, subject, message, paths, details
    }

    private unowned let ui: HistoryWindow
    private var log: HistoryTable { ui.history }
    private var sequence = 0
    private var interactive = false
    var settled: () -> Void = {}
    var catalogState: () -> RepoManagerState? = { nil }

    #if UI_TESTS
    // The probe owns a private pasteboard even if a test drives a real menu.
    static let testBoard = NSPasteboard.withUniqueName()
    #endif

    private var destination: NSPasteboard? {
        #if UI_TESTS
        return Self.testBoard
        #else
        guard CommandLine.arguments.dropFirst().first != "--check" else { return nil }
        return .general
        #endif
    }

    init(ui: HistoryWindow) {
        self.ui = ui
        super.init()
        log.table.copyRows = { [weak self] in self?.perform(.rows) }
        log.table.context = { [weak self] in self?.contextMenu() }
        ui.copyRows.menu?.delegate = self
    }

    func update(enabled: Bool) {
        if !enabled { sequence += 1 }
        interactive = enabled
        ui.copyRows.isEnabled = interactive && log.table.numberOfSelectedRows > 0
    }

    func menuNeedsUpdate(_ menu: NSMenu) {
        menu.removeAllItems()
        menu.addItem(withTitle: "Copy", action: nil, keyEquivalent: "")
        populate(menu, context: false)
    }

    private func contextMenu() -> NSMenu? {
        guard interactive, log.table.numberOfSelectedRows > 0 else { return nil }
        let menu = NSMenu()
        populate(menu, context: true)
        return menu
    }

    private func populate(_ menu: NSMenu, context: Bool) {
        menu.autoenablesItems = false
        let count = log.table.numberOfSelectedRows
        let single = count == 1
        func add(_ title: String, _ action: Action, enabled: Bool = true) {
            let item = menu.addItem(withTitle: title, action: #selector(invoke(_:)), keyEquivalent: "")
            item.identifier = NSUserInterfaceItemIdentifier(action.rawValue)
            item.tag = log.revision
            item.target = self
            item.isEnabled = interactive && count > 0 && enabled
        }
        add(single ? "Copy Row" : "Copy \(count) Rows", .rows)
        add(single ? "Copy Full SHA" : "Copy Full SHAs", .sha)
        add(single ? "Copy Subject" : "Copy Subjects", .subject)
        add("Copy Full Message", .message, enabled: single)
        add(single ? "Copy Worktree Path & Full SHA" : "Copy Worktree Paths & Full SHAs", .paths)
        if context && single {
            menu.addItem(.separator())
            add("Details…", .details, enabled: ui.inspect.isEnabled)
        }
    }

    @objc private func invoke(_ sender: NSMenuItem) {
        guard sender.tag == log.revision, sender.isEnabled,
              let key = sender.identifier?.rawValue, let action = Action(rawValue: key) else { return }
        perform(action)
    }

    private func perform(_ action: Action) {
        guard interactive, log.table.numberOfSelectedRows > 0 else { return }
        let entries = log.selection
        guard entries.count == log.table.numberOfSelectedRows else { return }
        sequence += 1
        if action == .details {
            if entries.count == 1 && ui.inspect.isEnabled { log.table.openDetails() }
            return
        }
        guard let board = destination else { return }
        let text: String
        switch action {
        case .rows:
            let columns = log.textColumns
            guard !columns.isEmpty else { return }
            text = log.table.selectedRowIndexes.map { index in
                columns.map { column in
                    self.log.text(for: column, row: index)
                        .replacingOccurrences(of: "\t", with: " ")
                        .replacingOccurrences(of: "\r", with: " ")
                        .replacingOccurrences(of: "\n", with: " ")
                }.joined(separator: "\t")
            }.joined(separator: "\n")
        case .sha:
            text = entries.map { $0.commit.sha }.joined(separator: "\n")
        case .subject:
            text = entries.map { $0.commit.subject }.joined(separator: "\n")
        case .paths:
            // Do not turn a literal path into additional rows or invent an
            // escaped path that could be mistaken for the actual checkout.
            guard entries.allSatisfy({ !$0.source.path.contains(where: \.isNewline) && !$0.source.path.contains("\t") }) else {
                ui.showStatus("A path contains a tab or line break. Copy the commit IDs separately.", warning: true)
                return
            }
            text = entries.map { $0.source.path + "\t" + $0.commit.sha }.joined(separator: "\n")
        case .message:
            if entries.count == 1 { readMessage(entries[0], board: board) }
            return
        case .details: return
        }
        publish(text, to: board, count: entries.count)
    }

    private func publish(_ text: String, to board: NSPasteboard, count: Int) {
        guard !text.isEmpty, text.utf8.count <= 8 * 1024 * 1024 else {
            ui.showStatus("Nothing copied. Choose nonempty text up to 8 MiB.", warning: true)
            return
        }
        board.clearContents()
        guard board.setString(text, forType: .string) else {
            ui.showStatus("Could not write the clipboard.", warning: true)
            return
        }
        ui.showStatus(count == 1 ? "Copied from 1 commit" : "Copied from \(count) commits")
    }

    private func readMessage(_ entry: LogEntry, board: NSPasteboard) {
        let ticket = sequence
        let revision = log.revision
        let changeCount = board.changeCount
        let catalog = catalogState()
        ui.showStatus("Checking the selected commit message…")
        DispatchQueue.global(qos: .userInitiated).async {
            let result = Result { () throws -> String in
                let endpoint = LinkEndpoint(location: entry.source, sha: entry.commit.sha)
                let detail = try entry.reference?.details(in: catalog) ?? CommitDetail.read(endpoint, catalog: catalog)
                guard detail.sha == entry.commit.sha else { throw ReaderError(message: "Commit changed.") }
                return detail.message
            }
            DispatchQueue.main.async {
                defer { self.settled() }
                // A late read must not replace another copy, or publish text
                // from a selection that has already moved to another scope.
                guard self.interactive, ticket == self.sequence, revision == self.log.revision else { return }
                guard let board = self.destination, board.changeCount == changeCount else {
                    self.ui.showStatus("Clipboard changed. Copy again if needed.", warning: true)
                    return
                }
                switch result {
                case .success(let message): self.publish(message, to: board, count: 1)
                case .failure(let error):
                    self.ui.showStatus("Message not copied. " + error.localizedDescription, warning: true)
                }
            }
        }
    }
}
