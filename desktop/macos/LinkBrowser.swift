import AppKit

@MainActor
final class LinkBrowser: NSObject, NSTableViewDelegate, NSTableViewDataSource, NSTextFieldDelegate {
    let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 860, height: 550),
                          styleMask: [.titled, .resizable], backing: .buffered, defer: false)
    let search = NSSearchField()
    let picker = NSPopUpButton(frame: .zero, pullsDown: false)
    let name = NSTextField()
    let rename = NSButton(title: "Rename", target: nil, action: nil)
    let table = NSTableView()
    let open = NSButton(title: "Open Commit", target: nil, action: nil)
    let add = NSButton(title: "Add Current", target: nil, action: nil)
    let remove = NSButton(title: "Remove Link…", target: nil, action: nil)
    let close = NSButton(title: "Close", target: nil, action: nil)
    let confirmRemove = NSButton(title: "Remove Link", target: nil, action: nil)
    let keep = NSButton(title: "Keep", target: nil, action: nil)
    let status = label("", size: 13, weight: .medium)
    let sha = label("")
    private let repository = label("", size: 14, weight: .semibold)
    private let groups: [WorkGroup]
    private let current: LinkEndpoint?
    private let onClose: () -> Void
    private let onOpen: (LinkEndpoint) -> Void
    private let onAdd: (UUID) -> Void
    private let onRemove: (UUID, LinkEndpoint) -> Void
    private let onRename: (UUID, String) -> Void
    var onGroupChange: (() -> Void)?

    private var matches = [WorkGroup]()
    private var group: WorkGroup?
    var groupID: UUID? { group?.id }
    var rows: [LinkEndpoint] { group?.commits ?? [] }
    var selected: LinkEndpoint? { rows.indices.contains(table.selectedRow) ? rows[table.selectedRow] : nil }
    private var pendingRemoval: LinkEndpoint?

    // One linked checkout may be missing while another still has the same commit.
    private struct CheckKey: Hashable {
        let id: LogEntry.ID
        let root: Data
        let gitDir: Data
        let memberId: String?
        let scope: RefScope?

        init(_ endpoint: LinkEndpoint) {
            id = endpoint.id
            root = Data(endpoint.location.path.utf8)
            gitDir = Data(endpoint.location.gitDir.utf8)
            memberId = endpoint.location.memberId
            scope = endpoint.scope
        }
    }
    private var checks = [CheckKey: EndpointStatus]()

    init(groups: [WorkGroup], current: LinkEndpoint?, focused: UUID?,
         onClose: @escaping () -> Void, onOpen: @escaping (LinkEndpoint) -> Void,
         onAdd: @escaping (UUID) -> Void, onRemove: @escaping (UUID, LinkEndpoint) -> Void,
         onRename: @escaping (UUID, String) -> Void) {
        func rank(_ group: WorkGroup) -> Int {
            if group.id == focused { return 0 }
            return group.commits.contains { $0.id == current?.id } ? 1 : 2
        }
        self.groups = groups.sorted { rank($0) < rank($1) }
        self.current = current
        self.onClose = onClose
        self.onOpen = onOpen
        self.onAdd = onAdd
        self.onRemove = onRemove
        self.onRename = onRename
        super.init()
        configureWindow()
        filterGroups()
    }

    private func configureWindow() {
        window.title = "Linked Work"
        window.isReleasedWhenClosed = false
        window.isRestorable = false
        window.contentMinSize = NSSize(width: 800, height: 470)
        let title = label("Linked Work", size: 20, weight: .semibold)
        let hint = label("Local links only. Browsing keeps your work target and draft.", color: .secondaryLabelColor)
        search.placeholderString = "Find a group"
        search.sendsSearchStringImmediately = true
        search.setAccessibilityLabel("Search groups by name")
        search.target = self
        search.action = #selector(filterGroups)
        search.widthAnchor.constraint(equalToConstant: 240).isActive = true
        picker.target = self
        picker.action = #selector(chooseGroup)
        picker.setAccessibilityLabel("Linked work groups")
        name.placeholderString = "Group name"
        name.delegate = self
        name.setAccessibilityLabel("Edit group name")
        let source = label(current.map { "Current    \($0.location.title)    ·    \($0.sha.prefix(12))" }
                           ?? "No commit selected in the log", weight: .medium)
        source.toolTip = current?.location.path
        for (button, action) in [(rename, #selector(renameGroup)), (open, #selector(openCommit)),
                                 (add, #selector(addCurrent)), (close, #selector(dismiss)),
                                 (remove, #selector(askRemoval)), (confirmRemove, #selector(removeConfirmed)),
                                 (keep, #selector(cancelRemoval))] {
            button.target = self
            button.action = action
        }
        close.keyEquivalent = "\u{1b}"
        open.bezelColor = .systemBlue
        confirmRemove.bezelColor = .systemRed
        repository.isSelectable = true
        sha.isSelectable = true
        sha.font = .monospacedSystemFont(ofSize: 13, weight: .regular)

        let list = NSScrollView()
        list.hasVerticalScroller = true
        list.autohidesScrollers = true
        list.borderType = .bezelBorder
        list.setContentHuggingPriority(.defaultLow, for: .vertical)
        table.headerView = nil
        let column = NSTableColumn(identifier: NSUserInterfaceItemIdentifier("Member"))
        column.resizingMask = .autoresizingMask
        table.addTableColumn(column)
        table.columnAutoresizingStyle = .uniformColumnAutoresizingStyle
        table.rowHeight = 53
        table.usesAlternatingRowBackgroundColors = true
        table.setAccessibilityLabel("Commits in selected group")
        table.dataSource = self
        table.delegate = self
        list.documentView = table

        func line(_ views: [NSView]) -> NSStackView {
            let stack = NSStackView(views: views)
            stack.distribution = .fill
            stack.spacing = 10
            return stack
        }
        for item in [picker, name, source, hint, status] {
            item.setContentHuggingPriority(.defaultLow, for: .horizontal)
            item.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        }
        let content = Surface()
        content.orientation = .vertical
        content.alignment = .leading
        content.distribution = .fill
        content.spacing = 10
        content.edgeInsets = NSEdgeInsets(top: 18, left: 20, bottom: 16, right: 20)
        let items: [NSView] = [
            line([title, hint]), line([search, picker]), line([name, rename]),
            line([source, add]), list, repository, sha, line([status, keep, confirmRemove]),
            line([remove, NSView(), close, open]),
        ]
        for item in items {
            content.addArrangedSubview(item)
            item.widthAnchor.constraint(equalTo: content.widthAnchor, constant: -40).isActive = true
        }
        window.contentView = content
        window.setContentSize(NSSize(width: 860, height: 550))
        window.initialFirstResponder = table
    }

    @objc private func filterGroups() {
        let query = search.stringValue.trimmingCharacters(in: .whitespacesAndNewlines)
        matches = groups.filter { query.isEmpty || $0.name.localizedCaseInsensitiveContains(query) }
        picker.removeAllItems()
        for match in matches {
            let title = "\(match.name)    ·    \(match.commits.count) commits"
            picker.menu?.addItem(NSMenuItem(title: title, action: nil, keyEquivalent: ""))
        }
        picker.isEnabled = !matches.isEmpty
        if !matches.isEmpty { picker.selectItem(at: matches.firstIndex { $0.id == groupID } ?? 0) }
        chooseGroup()
    }

    @objc private func chooseGroup() {
        let old = groupID
        let index = picker.indexOfSelectedItem
        group = matches.indices.contains(index) ? matches[index] : nil
        name.stringValue = group?.name ?? ""
        name.isEnabled = group != nil
        table.deselectAll(nil)
        table.reloadData()
        if !rows.isEmpty {
            let row = rows.firstIndex { $0.id == current?.id } ?? 0
            table.selectRowIndexes(IndexSet(integer: row), byExtendingSelection: false)
            table.scrollRowToVisible(row)
        }
        cancelRemoval()
        if old != groupID { onGroupChange?() }
    }

    func update(_ endpoint: LinkEndpoint, status: EndpointStatus) {
        let key = CheckKey(endpoint)
        checks[key] = status
        if let row = rows.firstIndex(where: { CheckKey($0) == key }) {
            table.reloadData(forRowIndexes: IndexSet(integer: row), columnIndexes: [0])
            refresh()
        }
    }

    func showError(_ message: String) {
        cancelRemoval()
        status.stringValue = message
        status.toolTip = message
        status.textColor = .systemRed
    }

    private func refresh() {
        let confirming = pendingRemoval != nil
        keep.isHidden = !confirming
        confirmRemove.isHidden = !confirming
        open.isEnabled = !confirming && selected.flatMap { checks[CheckKey($0)] }?.state == "available"
        remove.isEnabled = !confirming && selected != nil
        let existing = rows.first { $0.id == current?.id }
        let replace = current.map { existing?.location.sameWorktree(as: $0.location) == false || existing?.scope != $0.scope } ?? false
        add.title = replace ? (existing?.scope != current?.scope ? "Use This Log" : "Use This Checkout") : "Add Current"
        add.toolTip = replace ? "Replace this commit’s saved checkout with the one in the log." :
            "Link the current log commit to this group."
        add.isEnabled = !confirming && current != nil && group != nil && (existing == nil || replace)
        let proposed = name.stringValue.trimmingCharacters(in: .whitespacesAndNewlines)
        rename.isEnabled = !confirming && group != nil && !proposed.isEmpty && proposed != group?.name
        repository.stringValue = selected.map { "Saved    \($0.location.title)    ·    \($0.location.shortIdentity)" } ?? ""
        repository.toolTip = selected?.location.path
        sha.stringValue = selected?.sha ?? ""
        guard !confirming, let selected else { return }
        let result = checks[CheckKey(selected)]?.state
        switch result {
        case "available":
            status.stringValue = "Verified in this checkout. Opening the log keeps the work target pinned."
            status.textColor = .secondaryLabelColor
        case "missing_checkout":
            status.stringValue = "Reconnect the folder or select this exact commit in a sibling worktree and use that checkout."
            status.textColor = .systemOrange
        case "identity_changed":
            status.stringValue = "A different checkout occupies the saved path. No new repository was linked."
            status.textColor = .systemOrange
        case "outside_history":
            status.stringValue = selected.scope == nil ? "The object exists outside this HEAD history. A branch switch or rewrite may explain it." : "The saved reference was removed or no longer contains this commit."
            status.textColor = .systemOrange
        case "missing_commit":
            status.stringValue = "This commit is absent locally. No fetch or replacement was attempted."
            status.textColor = .systemOrange
        case nil:
            status.stringValue = "Checking this checkout and commit…"
            status.textColor = .secondaryLabelColor
        default:
            status.stringValue = "Could not verify the saved commit. Reopen Linked Work to check again."
            status.textColor = .systemOrange
        }
        status.toolTip = status.stringValue
    }

    @objc private func cancelRemoval() {
        pendingRemoval = nil
        status.stringValue = group == nil ? "No matching groups." : "Select a verified commit to open its original checkout."
        status.textColor = .secondaryLabelColor
        status.toolTip = nil
        refresh()
    }

    @objc private func askRemoval() {
        guard let selected else { return }
        pendingRemoval = selected
        status.stringValue = rows.count <= 2 ? "Unlink the entire group? Both commits stay in Git." :
            "Remove \(selected.sha.prefix(12)) from this group? The commit stays in Git."
        status.textColor = .systemOrange
        confirmRemove.title = rows.count <= 2 ? "Unlink Group" : "Remove Link"
        refresh()
    }

    @objc private func removeConfirmed() {
        guard let id = groupID, let pendingRemoval, pendingRemoval == selected else { return }
        onRemove(id, pendingRemoval)
    }

    @objc private func openCommit() {
        guard let selected, open.isEnabled else { return }
        onOpen(selected)
    }

    @objc private func addCurrent() {
        guard let id = groupID, add.isEnabled else { return }
        onAdd(id)
    }

    @objc private func renameGroup() {
        guard let id = groupID, rename.isEnabled else { return }
        onRename(id, name.stringValue.trimmingCharacters(in: .whitespacesAndNewlines))
    }

    @objc private func dismiss() { onClose() }

    func controlTextDidChange(_ obj: Notification) { refresh() }

    func tableViewSelectionDidChange(_ notification: Notification) { cancelRemoval() }

    func numberOfRows(in tableView: NSTableView) -> Int { rows.count }

    func tableView(_ tableView: NSTableView, viewFor column: NSTableColumn?, row: Int) -> NSView? {
        let endpoint = rows[row]
        let check = checks[CheckKey(endpoint)]
        let labels = ["checking": "Checking…", "available": "Available", "missing_checkout": "Missing checkout",
                      "identity_changed": "Identity changed", "missing_commit": "Missing commit",
                      "outside_history": "Outside history", "invalid_id": "Invalid ID", "error": "Check failed"]
        let state = check?.state ?? "checking"
        let location = endpoint.location
        let here = current.map { $0.location.sameWorktree(as: location) } == true
        let suffix = here ? "  ·  Current" : "  ·  Same commit"
        let repo = label(location.folder + (endpoint.id == current?.id ? suffix : ""), weight: .semibold)
        let ref = endpoint.scope?.title ?? (state == "available" ? (check?.branchLabel ?? "") : "Saved: " + location.branch)
        let identity = String(location.family.dropFirst("sha256:".count).prefix(8))
        let branch = label("\(ref)    ·    \(identity)", size: 12, color: .secondaryLabelColor)
        let short = label(String(endpoint.sha.prefix(12)), color: .secondaryLabelColor)
        short.font = .monospacedSystemFont(ofSize: 12, weight: .regular)
        let subject = label(check?.subject ?? "—", size: 14)
        let badge = label(labels[state] ?? "Check failed", size: 12, weight: .medium)
        badge.textColor = state == "available" ? .systemGreen : (state == "checking" ? .secondaryLabelColor : .systemOrange)
        let place = NSStackView(views: [repo, branch])
        let commit = NSStackView(views: [subject, short])
        for stack in [place, commit] {
            stack.orientation = .vertical
            stack.alignment = .leading
            stack.spacing = 3
        }
        place.widthAnchor.constraint(equalToConstant: 196).isActive = true
        badge.widthAnchor.constraint(equalToConstant: 132).isActive = true
        commit.setContentHuggingPriority(.defaultLow, for: .horizontal)
        let cell = NSStackView(views: [place, commit, badge])
        cell.distribution = .fill
        cell.spacing = 12
        cell.edgeInsets = NSEdgeInsets(top: 0, left: 10, bottom: 0, right: 8)
        cell.toolTip = location.path
        return cell
    }
}
