import AppKit

// A shared window undo stack must not paste one worktree's text into another.
private final class MessageEditor: NSTextView {
    private let edits = UndoManager()
    override var undoManager: UndoManager? { edits }
}

private final class ChangeList: NSTableView {
    override func keyDown(with event: NSEvent) {
        guard event.charactersIgnoringModifiers == " ", selectedRow >= 0 else {
            super.keyDown(with: event)
            return
        }
        let cell = view(atColumn: 0, row: selectedRow, makeIfNecessary: true) as? NSStackView
        (cell?.arrangedSubviews.first as? NSButton)?.performClick(nil)
    }
}

@MainActor
final class DraftPanel: NSObject, NSTableViewDataSource, NSTableViewDelegate, NSTextViewDelegate {
    let view = Surface()
    let target = label("No work target", size: 16, weight: .semibold)
    let showLog = NSButton(title: "Show Log", target: nil, action: nil)
    let summary = label("Open a working tree", size: 12, color: .secondaryLabelColor)
    let filter = NSSearchField()
    let useStaged = NSButton(title: "Select Staged", target: nil, action: nil)
    let review = NSButton(title: "Review Changes…", target: nil, action: nil)
    let table: NSTableView = ChangeList()
    let message: NSTextView = MessageEditor()
    let saved = label("", size: 12, color: .secondaryLabelColor)
    let selection = label("0 selected", size: 12, weight: .medium)
    let notice = label("", size: 12, weight: .medium, color: .systemOrange)
    var onUpdate: (Draft) -> Void = { _ in }

    private(set) var draft: Draft?
    private(set) var changes: [Change]?
    private var rows = [Change]()
    private var ambiguous = Set<Data>()
    private var stale = Set<Data>()

    override init() {
        super.init()
        view.orientation = .vertical
        view.distribution = .fill
        view.alignment = .leading
        view.spacing = 10
        view.edgeInsets = NSEdgeInsets(top: 12, left: 16, bottom: 16, right: 16)
        view.detachesHiddenViews = false

        let title = label("WORK TARGET", size: 12, weight: .bold, color: .systemTeal)
        let draftTitle = label("Commit draft", size: 15, weight: .semibold)
        let reminder = label("Checkboxes never stage files.", size: 12)
        review.bezelColor = .systemBlue
        review.isEnabled = false
        review.toolTip = "Review the pinned worktree's staged and unstaged changes"
        useStaged.isEnabled = false
        useStaged.toolTip = "Replace draft choices with the currently staged paths. The index stays unchanged."
        target.isSelectable = true
        showLog.isEnabled = false
        filter.placeholderString = "Filter changed files"
        filter.setAccessibilityLabel("Filter changed files for the work target")
        filter.target = self
        filter.action = #selector(filterChanged)
        filter.sendsSearchStringImmediately = true

        let list = NSScrollView()
        list.hasVerticalScroller = true
        list.autohidesScrollers = true
        list.borderType = .bezelBorder
        list.setContentHuggingPriority(.defaultLow, for: .vertical)
        table.headerView = nil
        let column = NSTableColumn(identifier: NSUserInterfaceItemIdentifier("Change"))
        column.resizingMask = .autoresizingMask
        table.addTableColumn(column)
        table.columnAutoresizingStyle = .uniformColumnAutoresizingStyle
        table.rowHeight = 48
        table.usesAlternatingRowBackgroundColors = true
        table.setAccessibilityLabel("Select paths for this draft only")
        table.delegate = self
        table.dataSource = self
        list.documentView = table

        let editor = NSScrollView()
        editor.borderType = .bezelBorder
        editor.hasVerticalScroller = true
        editor.autohidesScrollers = true
        message.isRichText = false
        message.importsGraphics = false
        message.isAutomaticQuoteSubstitutionEnabled = false
        message.isAutomaticDashSubstitutionEnabled = false
        message.isAutomaticSpellingCorrectionEnabled = false
        message.allowsUndo = true
        message.font = .systemFont(ofSize: 14)
        message.isHorizontallyResizable = false
        message.isVerticallyResizable = true
        message.autoresizingMask = [.width]
        message.textContainer?.widthTracksTextView = true
        message.textContainerInset = NSSize(width: 6, height: 9)
        message.setAccessibilityLabel("Local commit message draft for work target")
        message.isEditable = false
        message.delegate = self
        editor.documentView = message
        editor.heightAnchor.constraint(equalToConstant: 142).isActive = true

        let heading = NSStackView(views: [title, showLog])
        let subheading = NSStackView(views: [draftTitle, saved])
        heading.distribution = .fill
        subheading.distribution = .fill
        title.setContentHuggingPriority(.defaultLow, for: .horizontal)
        draftTitle.setContentHuggingPriority(.defaultLow, for: .horizontal)
        let picks = NSStackView(views: [selection, useStaged])
        picks.distribution = .fill
        selection.setContentHuggingPriority(.defaultLow, for: .horizontal)
        for item in [heading, target, summary, filter, list, picks, notice, subheading, editor, reminder, review] {
            view.addArrangedSubview(item)
            item.widthAnchor.constraint(equalTo: view.widthAnchor, constant: -32).isActive = true
        }
    }

    func present(_ page: Page?, pinned: Location, existing: Draft?, draftEnabled: Bool) {
        let location = page?.location ?? pinned
        let next = existing ?? Draft(location: location, head: page?.head)
        let switched = draft?.location.sameWorktree(as: location) != true
        if switched || message.string != next.message {
            message.string = next.message
            message.undoManager?.removeAllActions()
            message.setSelectedRange(NSRange(location: next.message.utf16.count, length: 0))
        }
        if switched { filter.stringValue = "" }
        draft = next
        changes = page?.changes
        showLog.isEnabled = page != nil
        useStaged.isEnabled = draftEnabled && changes?.contains(where: { $0.staged }) == true
        message.isEditable = page != nil && draftEnabled
        filter.isEnabled = changes != nil
        saved.stringValue = message.isEditable ? "Local only" : "Read only"
        if let changes {
            let conflicts = changes.filter(\.conflict).count
            let counts = "\(changes.filter(\.staged).count) staged  ·  \(changes.filter(\.unstaged).count) unstaged  ·  \(changes.filter(\.untracked).count) new"
            summary.stringValue = changes.isEmpty ? "Working tree clean" : counts + (conflicts > 0 ? "  ·  \(conflicts) conflicts" : "")
        } else {
            summary.stringValue = page == nil ? "Target unavailable" : "Status unavailable  ·  Reload to retry"
        }
        summary.toolTip = page?.changesError ?? summary.stringValue
        notice.stringValue = ""
        notice.toolTip = nil
        notice.textColor = .systemOrange
        if existing != nil && page != nil && (next.head != page?.head || next.location.branch != location.branch) {
            notice.stringValue = "HEAD changed since this draft began. Review files."
        }
        refresh()
    }

    func chooseStaged(_ page: Page) {
        guard let changes, let draft else { return }
        let chosen = changes.filter { $0.staged && !ambiguous.contains(Data($0.path.utf8)) }
        let updated = Draft(location: page.location, head: page.head, message: draft.message, files: chosen)
        filter.stringValue = ""
        present(page, pinned: page.location, existing: updated, draftEnabled: true)
        onUpdate(updated)
    }

    func textDidChange(_ notification: Notification) {
        guard message.isEditable, var current = draft else { return }
        current.message = message.string
        draft = current
        onUpdate(current)
    }

    @objc private func filterChanged() { refresh() }

    private func refresh() {
        guard let draft else { return }
        // A staged deletion and a new untracked file can share a name.
        let byPath = Dictionary(grouping: changes ?? []) { Data($0.path.utf8) }
        ambiguous = Set(byPath.filter { $0.value.count > 1 }.keys)
        stale = Set(draft.files.compactMap { file in
            let key = Data(file.path.utf8)
            return byPath[key] == [file] ? nil : key
        })
        let missing = draft.files.filter { byPath[Data($0.path.utf8)] == nil }
        let query = filter.stringValue
        rows = (missing + (changes ?? [])).filter {
            query.isEmpty || $0.path.localizedCaseInsensitiveContains(query) ||
                $0.original?.localizedCaseInsensitiveContains(query) == true
        }
        selection.stringValue = stale.isEmpty ? "\(draft.files.count) selected for draft" : "Review required (\(stale.count))"
        selection.textColor = stale.isEmpty ? .labelColor : .systemOrange
        table.reloadData()
    }

    @objc private func toggle(_ button: NSButton) {
        guard rows.indices.contains(button.tag), changes != nil, var current = draft else { return }
        current.toggle(rows[button.tag])
        draft = current
        refresh()
        onUpdate(current)
    }

    func numberOfRows(in tableView: NSTableView) -> Int { rows.count }

    func tableView(_ tableView: NSTableView, viewFor column: NSTableColumn?, row: Int) -> NSView? {
        let file = rows[row]
        let checked = draft?.has(file.path) == true
        let box = NSButton(checkboxWithTitle: "", target: self, action: #selector(toggle(_:)))
        box.state = checked ? .on : .off
        box.tag = row
        let duplicate = ambiguous.contains(Data(file.path.utf8))
        box.isEnabled = changes != nil && message.isEditable && (checked || (!file.conflict && !duplicate))
        let name = file.original.map { "\($0) → \(file.path)" } ?? file.path
        let filename = label(name, weight: .medium)
        let needsReview = stale.contains(Data(file.path.utf8))
        let text: String
        if duplicate {
            text = "Multiple states  ·  " + file.description
        } else if needsReview && !(changes ?? []).contains(file) {
            text = changes == nil ? "Status unavailable" : "No longer in changed files"
        } else {
            text = (needsReview ? "Review selection  ·  " : "") + file.description
        }
        box.setAccessibilityLabel("Draft only, \(name), \(text)")
        let state = label(text, size: 12, color: needsReview || file.conflict ? .systemOrange : .secondaryLabelColor)
        let labels = NSStackView(views: [filename, state])
        labels.orientation = .vertical
        labels.alignment = .leading
        labels.spacing = 3
        let cell = NSStackView(views: [box, labels])
        cell.edgeInsets = NSEdgeInsets(top: 0, left: 6, bottom: 0, right: 4)
        cell.toolTip = name + "\n" + text
        return cell
    }
}
