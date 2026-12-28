import AppKit

// A shared window undo stack must not paste one worktree's text into another.
private final class MessageEditor: NSTextView {
    private let edits = UndoManager()
    override var undoManager: UndoManager? { edits }
}

private final class ChangeList: NSTableView {
    override func keyDown(with event: NSEvent) {
        guard selectedRow >= 0,
              let cell = view(atColumn: 0, row: selectedRow, makeIfNecessary: true) as? NSStackView else {
            super.keyDown(with: event)
            return
        }
        if event.charactersIgnoringModifiers == " " {
            (cell.arrangedSubviews.first as? NSButton)?.performClick(nil)
        } else if let disclosure = cell.arrangedSubviews.dropFirst().first as? NSButton,
                  (event.specialKey == .leftArrow && disclosure.state == .on) ||
                  (event.specialKey == .rightArrow && disclosure.state == .off) {
            disclosure.performClick(nil)
        } else {
            super.keyDown(with: event)
        }
    }
}

@MainActor
final class DraftPanel: NSObject, NSTableViewDataSource, NSTableViewDelegate, NSTextViewDelegate {
    let view = Surface()
    let targetHeading = label("WORK TARGET", size: 12, weight: .bold, color: .systemTeal)
    let target = label("No work target", size: 16, weight: .semibold)
    let showLog = NSButton(title: "Show Log", target: nil, action: nil)
    let changesButton = NSButton(title: "Changes", target: nil, action: nil)
    let changeScope = NSSegmentedControl(labels: ["All", "Staged", "Unstaged"], trackingMode: .selectOne,
                                         target: nil, action: nil)
    let summary = label("Open a working tree", size: 12, color: .secondaryLabelColor)
    let filter = NSSearchField()
    let layout = NSSegmentedControl(labels: ["Flat", "Tree"], trackingMode: .selectOne, target: nil, action: nil)
    let selectAll = NSButton(checkboxWithTitle: "Select All", target: nil, action: nil)
    let useStaged = NSButton(title: "Select Staged", target: nil, action: nil)
    let reviewHead = NSButton(title: "Keep Message & Review New HEAD…", target: nil, action: nil)
    let stage = NSButton(title: "Review Stage…", target: nil, action: nil)
    let review = NSButton(title: "Review Commit…", target: nil, action: nil)
    let table: NSTableView = ChangeList()
    let message: NSTextView = MessageEditor()
    let saved = label("", size: 12, color: .secondaryLabelColor)
    let selection = label("0 selected", size: 12, weight: .medium)
    let linkLast = NSButton(title: "Mark", target: nil, action: nil)
    let notice = label("", size: 12, weight: .medium, color: .systemOrange)
    var onLayoutChange: (Bool) -> Void = { _ in }
    var onUpdate: (Draft) -> Void = { _ in }
    var onInspection: (Change?, String?) -> Void = { _, _ in }

    private(set) var draft: Draft?
    private(set) var inspected: Change?
    private(set) var needsHeadReview = false
    private(set) var changes: [Change]?
    private var rows = [DraftRow]()
    private var reloadingRows = false
    private var eligible = [Change]()
    private var checkedPaths = Set<Data>()
    private var collapsed = Set<Data>()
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

        let title = targetHeading
        let draftTitle = label("Commit draft", size: 15, weight: .semibold)
        let reminder = label("Draft choices alone never stage or commit files.", size: 12)
        stage.isEnabled = false
        stage.toolTip = "Review staging the full working versions of selected files."
        review.bezelColor = .systemBlue
        review.isEnabled = false
        review.toolTip = "Review the staged versions for a local commit."
        useStaged.isEnabled = false
        useStaged.toolTip = "Replace draft choices with the currently staged paths. The index stays unchanged."
        reviewHead.isHidden = true
        reviewHead.isEnabled = false
        reviewHead.toolTip = "Compare the saved draft and current work target before clearing draft file choices."
        target.isSelectable = true
        showLog.isEnabled = false
        changesButton.toolTip = "Inspect staged and working changes in the pinned work target."
        changeScope.selectedSegment = 0
        changeScope.target = self
        changeScope.action = #selector(scopeChanged)
        changeScope.setAccessibilityLabel("Changes to inspect, independent of draft versions")
        changeScope.setToolTip("Show both sides of each change.", forSegment: 0)
        changeScope.setToolTip("Compare HEAD with the index.", forSegment: 1)
        changeScope.setToolTip("Compare the index with working files, including untracked files.", forSegment: 2)
        filter.placeholderString = "Filter changed files"
        filter.setAccessibilityLabel("Filter changed files for the work target")
        filter.target = self
        filter.action = #selector(filterChanged)
        filter.sendsSearchStringImmediately = true

        layout.selectedSegment = 0
        layout.target = self
        layout.action = #selector(layoutChanged)
        layout.setAccessibilityLabel("Changed files layout")
        selectAll.allowsMixedState = true
        selectAll.target = self
        selectAll.action = #selector(toggleAll)
        selectAll.isEnabled = false
        selectAll.toolTip = "Toggle all matches, including collapsed folders. New mixed choices use Staged."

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
        table.rowHeight = 44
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
        // Retain four visible rows when the window is at its minimum height.
        list.heightAnchor.constraint(greaterThanOrEqualToConstant: 204).isActive = true
        let preferredHeight = editor.heightAnchor.constraint(equalToConstant: 142)
        preferredHeight.priority = .defaultHigh
        preferredHeight.isActive = true

        let heading = NSStackView(views: [title, changesButton])
        let status = NSStackView(views: [summary, showLog])
        summary.setContentHuggingPriority(.defaultLow, for: .horizontal)
        status.distribution = .fill
        let filters = NSStackView(views: [filter, changeScope])
        filters.orientation = .vertical
        filters.detachesHiddenViews = true
        filter.widthAnchor.constraint(equalTo: filters.widthAnchor).isActive = true
        changeScope.widthAnchor.constraint(equalTo: filters.widthAnchor).isActive = true
        changeScope.isHidden = true
        let subheading = NSStackView(views: [draftTitle, saved])
        heading.distribution = .fill
        subheading.distribution = .fill
        title.setContentHuggingPriority(.defaultLow, for: .horizontal)
        draftTitle.setContentHuggingPriority(.defaultLow, for: .horizontal)
        let picks = NSStackView(views: [selection, useStaged, reviewHead])
        picks.distribution = .fill
        picks.detachesHiddenViews = true
        selection.setContentHuggingPriority(.defaultLow, for: .horizontal)
        let options = NSStackView(views: [selectAll, NSView(), layout])
        options.distribution = .fill
        layout.widthAnchor.constraint(equalToConstant: 116).isActive = true
        let actions = NSStackView(views: [stage, review])
        actions.distribution = .fillEqually
        linkLast.controlSize = .small
        linkLast.isHidden = true
        let receipt = NSStackView(views: [notice, linkLast])
        receipt.distribution = .fill
        receipt.detachesHiddenViews = true
        notice.setContentHuggingPriority(.defaultLow, for: .horizontal)
        for item in [heading, target, status, filters, options, list, picks, receipt, subheading, editor, reminder, actions] {
            view.addArrangedSubview(item)
            item.widthAnchor.constraint(equalTo: view.widthAnchor, constant: -32).isActive = true
        }
    }

    func present(_ page: Page?, pinned: Location, existing: Draft?, draftEnabled: Bool) {
        let location = page?.location ?? pinned
        let next = existing ?? Draft(location: location, head: page?.head)
        let switched = draft?.location.sameWorktree(as: location) != true
        if switched || !message.string.utf8.elementsEqual(next.message.utf8) {
            message.string = next.message
            message.undoManager?.removeAllActions()
            message.setSelectedRange(NSRange(location: next.message.utf16.count, length: 0))
        }
        if switched {
            filter.stringValue = ""
            collapsed.removeAll()
            changeScope.selectedSegment = 0
        }
        draft = next
        changes = page?.changes
        showLog.isEnabled = page != nil
        needsHeadReview = page.map { existing?.needsHeadReview(on: $0) == true } ?? false
        let canReset = needsHeadReview && draftEnabled && page.flatMap { next.reviewingNewHead($0) } != nil
        reviewHead.isHidden = !canReset
        selection.isHidden = canReset
        useStaged.isHidden = canReset
        message.isEditable = page != nil && draftEnabled && !needsHeadReview
        useStaged.isEnabled = message.isEditable && changes?.contains(where: { $0.staged }) == true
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
        linkLast.isHidden = true
        notice.stringValue = ""
        notice.toolTip = nil
        notice.textColor = .systemOrange
        if needsHeadReview {
            let reason = next.location.memberId == nil ? "Older draft" : "HEAD changed"
            if canReset {
                notice.stringValue = reason + " · Review the work target."
            } else if changes == nil || !draftEnabled {
                notice.stringValue = reason + " · Draft review unavailable."
            } else {
                notice.stringValue = reason + " · Reload a local branch with a commit."
            }
            notice.toolTip = notice.stringValue
        }
        // An unchanged status code does not mean the file contents stayed the same.
        refresh(selectFirst: switched, reloadDiff: true)
    }

    func headReviewAlert(for page: Page) -> NSAlert? {
        guard let draft, let current = draft.reviewingNewHead(page), let head = current.head else { return nil }
        let alert = NSAlert()
        alert.messageText = "Keep this message for the current work target?"
        let legacy = draft.location.memberId == nil ?
            "This older draft cannot verify the original checkout generation.\n\n" : ""
        alert.informativeText = legacy + """
        Work target
        \(page.path)

        Saved draft · \(draft.location.branch)
        \(draft.head ?? "No commit recorded")

        Current HEAD · \(page.location.branch)
        \(head)

        This clears all draft file and version choices. Review and select files again. Git and other drafts stay unchanged.
        """
        alert.addButton(withTitle: "Cancel")
        alert.addButton(withTitle: "Keep Message & Review New HEAD")
        return alert
    }

    func chooseStaged(_ page: Page) {
        guard useStaged.isEnabled, let changes, let draft, !draft.needsHeadReview(on: page),
              draft.location.sameWorktree(as: page.location) else { return }
        let chosen = changes.filter { $0.staged && !ambiguous.contains($0.pathKey) }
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

    func setChangesVisible(_ visible: Bool) {
        guard visible == changeScope.isHidden else { return }
        changesButton.title = visible ? "Back to Log" : "Changes"
        changesButton.toolTip = visible ? "Return to the log without changing the work target." :
            "Inspect staged and working changes in the pinned work target."
        changeScope.isHidden = !visible
        changeScope.selectedSegment = 0
        inspected = nil
        table.setAccessibilityLabel(visible ? "Select a row to inspect. Check files for the draft." :
            "Select paths for this draft only")
        refresh(selectFirst: visible, reloadDiff: visible)
    }

    private var scope: String? {
        guard !changeScope.isHidden else { return nil }
        switch changeScope.selectedSegment {
        case 1: return "staged"
        case 2: return "unstaged"
        default: return nil
        }
    }

    @objc private func scopeChanged() {
        guard !changeScope.isHidden else { return }
        collapsed.removeAll()
        refresh(selectFirst: true, reloadDiff: true)
    }

    private func isEligible(_ file: Change) -> Bool {
        !file.conflict && !ambiguous.contains(file.pathKey) && !stale.contains(file.pathKey)
    }

    private func inspectableFile(at row: Int) -> Change? {
        guard rows.indices.contains(row), case .file(let file, _) = rows[row], isEligible(file) else { return nil }
        return file
    }

    func focusChange(path: String) -> Bool {
        let key = Data(path.utf8)
        guard !changeScope.isHidden,
              let row = rows.indices.first(where: { inspectableFile(at: $0)?.pathKey == key }) else { return false }
        table.selectRowIndexes(IndexSet(integer: row), byExtendingSelection: false)
        table.scrollRowToVisible(row)
        return true
    }

    func tableViewSelectionDidChange(_ notification: Notification) {
        if !reloadingRows { inspectSelection() }
    }

    private func inspectSelection(force: Bool = false) {
        guard !changeScope.isHidden else { return }
        let file = inspectableFile(at: table.selectedRow)
        guard force || file?.pathKey != inspected?.pathKey else { return }
        inspected = file
        onInspection(file, scope)
    }

    @objc private func filterChanged() {
        // Reveal hits even when their parent folder was collapsed.
        collapsed.removeAll()
        refresh()
    }

    private func state(for group: [Change]) -> NSControl.StateValue {
        let count = group.lazy.filter { self.checkedPaths.contains($0.pathKey) }.count
        if count == 0 { return .off }
        return count == group.count ? .on : .mixed
    }

    @objc private func layoutChanged() {
        refresh()
        onLayoutChange(layout.selectedSegment == 1)
    }

    private func refresh(selectFirst: Bool = false, reloadDiff: Bool = false, selecting row: Int? = nil) {
        guard let draft else {
            inspectSelection(force: reloadDiff)
            return
        }
        let previous = row ?? table.selectedRow
        let selected = rows.indices.contains(previous) ? rows[previous] : nil
        // A staged deletion and a new untracked file can share a name.
        let byPath = Dictionary(grouping: changes ?? [], by: \.pathKey)
        ambiguous = Set(byPath.filter { $0.value.count > 1 }.keys)
        stale = Set(draft.files.compactMap { file in
            let key = file.pathKey
            return byPath[key] == [file] ? nil : key
        })
        let missing = draft.files.filter { byPath[$0.pathKey] == nil }
        let query = filter.stringValue
        let side = scope
        let matches = (missing + (changes ?? [])).filter { file in
            if side == "staged" && !file.staged { return false }
            if side == "unstaged" && !(file.unstaged || file.untracked) { return false }
            return query.isEmpty || file.path.localizedCaseInsensitiveContains(query) ||
                file.original?.localizedCaseInsensitiveContains(query) == true
        }
        // A stale or ambiguous pick may only be removed explicitly on its row.
        eligible = matches.filter { isEligible($0) }
        checkedPaths = needsHeadReview ? [] : Set(draft.files.map(\.pathKey))
        selectAll.title = query.isEmpty && side == nil ? "Select All" : "Select Matches"
        selectAll.state = state(for: eligible)
        selectAll.isEnabled = message.isEditable && !eligible.isEmpty
        if layout.selectedSegment == 1 {
            rows = DraftRow.tree(matches, eligible: Set(eligible.map(\.pathKey)), collapsed: collapsed)
        } else {
            rows = matches.map { .file($0, depth: 0) }
        }

        let working = draft.workingPaths.count
        let counts = "\(draft.files.count - working) staged  ·  \(working) working"
        selection.stringValue = stale.isEmpty ? "Draft  ·  " + counts : "Review required (\(stale.count))"
        selection.textColor = stale.isEmpty ? .labelColor : .systemOrange
        // Reloading can briefly select a different path at the old row number.
        // Publish one inspection only after restoring the exact visible item.
        reloadingRows = true
        table.reloadData()
        var next = selectFirst ? nil : selected.flatMap { item in rows.firstIndex { $0.matches(item) } }
        if next == nil && !changeScope.isHidden {
            next = rows.indices.first { inspectableFile(at: $0) != nil }
        }
        if let next {
            table.selectRowIndexes(IndexSet(integer: next), byExtendingSelection: false)
            if !changeScope.isHidden { table.scrollRowToVisible(next) }
        } else {
            table.deselectAll(nil)
        }
        reloadingRows = false
        inspectSelection(force: reloadDiff)
    }

    private func update(_ current: Draft, selecting row: Int? = nil) {
        draft = current
        refresh(selecting: row)
        onUpdate(current)
    }

    @objc private func toggleAll() {
        guard selectAll.isEnabled, var current = draft else { return }
        current.toggleGroup(eligible)
        update(current)
    }

    @objc private func toggle(_ button: NSButton) {
        guard button.isEnabled, message.isEditable, rows.indices.contains(button.tag),
              changes != nil, var current = draft else { return }
        switch rows[button.tag] {
        case .file(let file, _): current.toggle(file)
        case .folder(_, _, let group): current.toggleGroup(group)
        }
        update(current, selecting: button.tag)
    }

    @objc private func toggleFolder(_ sender: NSButton) {
        guard rows.indices.contains(sender.tag), case .folder(let path, _, _) = rows[sender.tag] else { return }
        let key = Data(path.utf8)
        if !collapsed.insert(key).inserted { collapsed.remove(key) }
        refresh(selecting: sender.tag)
    }

    @objc private func chooseVersion(_ menu: NSPopUpButton) {
        guard message.isEditable, changes != nil, rows.indices.contains(menu.tag), var current = draft else { return }
        guard case .file(let file, _) = rows[menu.tag], menu.isEnabled, !stale.contains(file.pathKey) else { return }
        current.chooseWorking(menu.indexOfSelectedItem == 1, for: file)
        update(current, selecting: menu.tag)
    }

    func numberOfRows(in tableView: NSTableView) -> Int { rows.count }

    func tableView(_ tableView: NSTableView, heightOfRow row: Int) -> CGFloat {
        if case .folder = rows[row] { return 30 }
        return tableView.rowHeight
    }

    func tableView(_ tableView: NSTableView, viewFor column: NSTableColumn?, row: Int) -> NSView? {
        let box = NSButton(checkboxWithTitle: "", target: self, action: #selector(toggle(_:)))
        box.tag = row
        let cell = NSStackView(views: [box])
        cell.distribution = .fill
        cell.spacing = 6
        switch rows[row] {
        case .folder(let path, let depth, let group):
            box.allowsMixedState = true
            box.state = state(for: group)
            box.isEnabled = message.isEditable && !group.isEmpty
            box.setAccessibilityLabel("Draft files in \(path)")
            let disclosure = NSButton(title: "", target: self, action: #selector(toggleFolder(_:)))
            disclosure.bezelStyle = .disclosure
            disclosure.setButtonType(.pushOnPushOff)
            disclosure.state = collapsed.contains(Data(path.utf8)) ? .off : .on
            disclosure.widthAnchor.constraint(equalToConstant: 16).isActive = true
            disclosure.tag = row
            disclosure.setAccessibilityLabel("Expand or collapse \(path)")
            let title = label((path as NSString).lastPathComponent, weight: .semibold)
            title.setContentHuggingPriority(.defaultLow, for: .horizontal)
            cell.addArrangedSubview(disclosure)
            cell.addArrangedSubview(title)
            cell.addArrangedSubview(NSView())
            let selected = group.filter { checkedPaths.contains($0.pathKey) }.count
            let count = label("\(selected) / \(group.count)", size: 12, color: .secondaryLabelColor)
            count.setContentCompressionResistancePriority(.required, for: .horizontal)
            cell.addArrangedSubview(count)
            cell.edgeInsets = insets(for: depth)
            cell.toolTip = path
        case .file(let file, let depth):
            cell.edgeInsets = insets(for: depth)
            configureFile(cell, box: box, file: file, row: row)
        }
        return cell
    }

    private func insets(for depth: Int) -> NSEdgeInsets {
        // Reserve space for the version picker in deeply nested trees.
        NSEdgeInsets(top: 0, left: CGFloat(6 + min(depth, 8) * 12), bottom: 0, right: 4)
    }

    private func configureFile(_ cell: NSStackView, box: NSButton, file: Change, row: Int) {
        let checked = checkedPaths.contains(file.pathKey)
        box.state = checked ? .on : .off
        let duplicate = ambiguous.contains(file.pathKey)
        box.isEnabled = changes != nil && message.isEditable && (checked || (!file.conflict && !duplicate))
        let name = file.original.map { "\($0) → \(file.path)" } ?? file.path
        let shortName = layout.selectedSegment == 1 && file.original == nil ? (file.path as NSString).lastPathComponent : name
        let filename = label(shortName, weight: .medium)
        let needsReview = stale.contains(file.pathKey)
        let text: String
        if duplicate {
            text = "Multiple states  ·  " + file.description
        } else if needsReview && !(changes ?? []).contains(file) {
            text = changes == nil ? "Status unavailable" : "No longer in changed files"
        } else if needsReview {
            text = "Review selection  ·  " + file.description
        } else {
            text = file.mixed ? "Staged + further edits" : file.description
        }
        box.setAccessibilityLabel("Draft only, \(name), \(text)")
        let state = label(text, size: 12, color: needsReview || file.conflict ? .systemOrange : .secondaryLabelColor)
        let labels = NSStackView(views: [filename, state])
        labels.orientation = .vertical
        labels.alignment = .leading
        labels.spacing = 3
        labels.setContentHuggingPriority(.defaultLow, for: .horizontal)
        cell.addArrangedSubview(labels)
        cell.toolTip = name + "\n" + text + (file.mixed ? "\n" + file.description : "")
        if !needsReview && !duplicate && !file.conflict {
            let working = draft?.usesWorking(file) == true
            if file.mixed {
                let menu = NSPopUpButton(frame: .zero, pullsDown: false)
                menu.controlSize = .small
                menu.addItems(withTitles: ["Staged", "Working"])
                menu.selectItem(at: working ? 1 : 0)
                menu.tag = row
                menu.target = self
                menu.action = #selector(chooseVersion(_:))
                menu.isEnabled = checked && box.isEnabled
                menu.setAccessibilityLabel("Draft version of \(name)")
                menu.toolTip = checked ? "Draft version. Working includes all edits, including those made after staging." :
                    "Checking this file starts with Staged, even when inspecting unstaged edits."
                menu.widthAnchor.constraint(equalToConstant: 86).isActive = true
                cell.addArrangedSubview(menu)
            } else {
                let version = label(working ? "Working" : "Staged", size: 12, weight: .medium)
                version.textColor = checked ? .labelColor : .secondaryLabelColor
                version.setContentCompressionResistancePriority(.required, for: .horizontal)
                cell.addArrangedSubview(version)
            }
        }
    }
}
