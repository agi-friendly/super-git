import AppKit

private final class FetchTargets: NSTableView {
    override func keyDown(with event: NSEvent) {
        if event.charactersIgnoringModifiers == " ", selectedRow >= 0,
           let cell = view(atColumn: 0, row: selectedRow, makeIfNecessary: true) as? NSStackView,
           let box = cell.arrangedSubviews.first as? NSButton {
            if box.isEnabled { box.performClick(nil) }
        } else {
            super.keyDown(with: event)
        }
    }
}

@MainActor
final class FetchSheet: NSObject, NSTableViewDelegate, NSTableViewDataSource {
    let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 1100, height: 680),
                          styleMask: [.titled, .resizable], backing: .buffered, defer: false)
    let table: NSTableView = FetchTargets()
    let changes = NSTableView()
    let close = NSButton(title: "Back to Overview", target: nil, action: nil)
    let execute = NSButton(title: "Fetch Selected", target: nil, action: nil)
    let stop = NSButton(title: "Stop After Current", target: nil, action: nil)
    let inspect = NSButton(title: "Inspect Change…", target: nil, action: nil)
    let credential = NSButton(title: "Use Credential Once…", target: nil, action: nil)
    let removeCredential = NSButton(title: "Remove Credential", target: nil, action: nil)
    let retry = NSButton(title: "Review Fetch Again…", target: nil, action: nil)
    let summary = label("", weight: .medium)
    let note = label("", weight: .medium)
    var onSelect: (Int) -> Void = { _ in }
    var onToggle: (Int) -> Void = { _ in }

    private let title = label("", size: 21, weight: .semibold)
    private let focus = label("", size: 15, weight: .semibold)
    private let count = label("", size: 12, color: .secondaryLabelColor)
    private let detail = NSTextField(wrappingLabelWithString: "")
    private let safety = label("", color: .secondaryLabelColor)
    private let refs = NSTextView()
    private let preview = NSScrollView()
    private let commits = NSScrollView()
    private var rows = [FetchRow]()
    private var mode = ""
    private var updating = false
    private var selected: FetchRow? {
        rows.indices.contains(table.selectedRow) ? rows[table.selectedRow] : nil
    }

    override init() {
        super.init()
        window.title = "Fetch"
        window.isReleasedWhenClosed = false
        window.isRestorable = false
        window.contentMinSize = NSSize(width: 980, height: 615)
        close.keyEquivalent = "\u{1b}"
        execute.bezelColor = .systemBlue
        credential.isHidden = true
        removeCredential.isHidden = true
        credential.toolTip = "Attach a credential only to this HTTPS destination for the next approved fetch."
        removeCredential.toolTip = "Discard the credential and fetch without authentication."
        execute.isEnabled = false
        inspect.isEnabled = false
        stop.toolTip = "Finish the active fetch and skip queued repositories."
        retry.toolTip = "Prepare another review. Nothing is fetched until you confirm again."
        for field in [summary, note, detail, focus] { field.isSelectable = true }
        detail.maximumNumberOfLines = 2
        detail.heightAnchor.constraint(equalToConstant: 36).isActive = true
        detail.lineBreakMode = .byTruncatingTail
        summary.alignment = .right
        summary.setContentHuggingPriority(.defaultLow, for: .horizontal)
        focus.setContentHuggingPriority(.defaultLow, for: .horizontal)
        title.setContentCompressionResistancePriority(.required, for: .horizontal)
        count.setContentCompressionResistancePriority(.required, for: .horizontal)

        let targets = NSScrollView()
        targets.heightAnchor.constraint(equalToConstant: 250).isActive = true
        configure(table, in: targets, title: "Fetch targets and results by repository and remote", height: 54,
                  columns: [("Repository / Remote", 268), ("Tracking refs", 298),
                            ("Status", 120), ("Activity", 240)])
        configure(changes, in: commits, title: "New commits from the selected fetch", height: 30,
                  columns: [("Worktree / Ref", 168), ("Subject", 386), ("Author", 150),
                            ("Commit date", 116), ("Commit", 110)])
        refs.isEditable = false
        refs.isRichText = false
        refs.isAutomaticLinkDetectionEnabled = false
        refs.isSelectable = true
        refs.font = .monospacedSystemFont(ofSize: 13, weight: .regular)
        refs.textContainerInset = NSSize(width: 8, height: 10)
        refs.autoresizingMask = [.width]
        refs.textContainer?.widthTracksTextView = true
        refs.setAccessibilityLabel("Tracking refs for the selected repository")
        preview.hasVerticalScroller = true
        preview.autohidesScrollers = true
        preview.borderType = .bezelBorder
        preview.documentView = refs
        preview.setContentHuggingPriority(.defaultLow, for: .vertical)
        let header = NSStackView(views: [title, summary])
        let heading = NSStackView(views: [focus, count])
        let actions = NSStackView(views: [close, NSView(), credential, removeCredential, retry, inspect, stop, execute])
        for line in [header, heading, actions] { line.distribution = .fill }
        let content = Surface()
        content.orientation = .vertical
        content.alignment = .leading
        content.distribution = .fill
        content.spacing = 10
        content.edgeInsets = NSEdgeInsets(top: 16, left: 18, bottom: 16, right: 18)
        for item in [header, safety, targets, heading, detail, preview, commits, note, actions] {
            content.addArrangedSubview(item)
            item.widthAnchor.constraint(equalTo: content.widthAnchor, constant: -36).isActive = true
        }
        window.contentView = content
        window.setContentSize(NSSize(width: 1100, height: 680))
        window.initialFirstResponder = table
    }

    private func configure(_ list: NSTableView, in scroll: NSScrollView, title: String, height: CGFloat,
                           columns: [(String, Int)]) {
        list.rowHeight = height
        list.intercellSpacing = NSSize(width: 10, height: 0)
        list.usesAlternatingRowBackgroundColors = true
        list.allowsColumnReordering = false
        list.columnAutoresizingStyle = .uniformColumnAutoresizingStyle
        list.setAccessibilityLabel(title)
        for (index, item) in columns.enumerated() {
            let column = NSTableColumn(identifier: NSUserInterfaceItemIdentifier(item.0))
            column.title = item.0
            column.width = CGFloat(item.1)
            column.minWidth = index == 1 ? 190 : column.width
            column.resizingMask = index == 1 ? .autoresizingMask : []
            list.addTableColumn(column)
        }
        list.delegate = self
        list.dataSource = self
        scroll.hasVerticalScroller = true
        scroll.autohidesScrollers = true
        scroll.borderType = .bezelBorder
        scroll.setContentHuggingPriority(.defaultLow, for: .vertical)
        scroll.documentView = list
    }

    func display(_ rows: [FetchRow], selecting index: Int, mode: String, summary: String, note: String) {
        let running = mode == "running"
        let reviewing = mode == "review"
        let results = mode == "results"
        // A new progress report must not undo a stop already requested.
        if mode != self.mode { stop.isEnabled = running }
        self.mode = mode
        self.rows = rows
        self.summary.stringValue = visible(summary)
        self.summary.toolTip = self.summary.stringValue
        self.note.stringValue = visible(note)
        self.note.toolTip = self.note.stringValue
        let transports = rows.contains(where: \.isHTTPS) ? "HTTPS or local bare remotes" : "Local bare remotes only"
        safety.stringValue = transports + "    ·    Fast-forward tracking refs only    ·    No tags, prune, pull or push"
        title.stringValue = reviewing ? "Review Fetch  ·  Open Tabs" : (running ? "Fetching" : "Fetch Results")
        close.isEnabled = !running
        close.toolTip = reviewing ? "Return to Overview without fetching. One-time credentials are discarded." : nil
        stop.isHidden = !running
        retry.isHidden = !results
        retry.isEnabled = results
        execute.isHidden = !reviewing
        let checked = rows.filter(\.checked)
        execute.isEnabled = reviewing && (1...FetchRow.checkoutLimit).contains(FetchRow.approvedCheckouts(rows))
            && checked.allSatisfy { $0.status == "Ready" }
        execute.title = checked.isEmpty ? "Fetch Selected" : "Fetch Selected (\(checked.count))"
        inspect.isHidden = !results
        commits.isHidden = !results
        preview.isHidden = results
        updating = true
        table.deselectAll(nil)
        table.reloadData()
        if rows.indices.contains(index) {
            table.selectRowIndexes(IndexSet(integer: index), byExtendingSelection: false)
            table.scrollRowToVisible(index)
        }
        updating = false
        showSelection()
    }

    // Only a deliberate hover should expose an absolute remote path, even
    // if a progress message includes it while this sheet is being captured.
    private func visible(_ text: String) -> String {
        rows.reduce(text) { value, row in
            guard row.path.hasPrefix("/"), row.path.count > 1 else { return value }
            return value.replacingOccurrences(of: row.path, with: row.source)
        }
    }

    private func showSelection() {
        let results = mode == "results"
        let row = selected
        let supportsCredential = mode == "review" && row?.status == "Ready" &&
            row?.isHTTPS == true && row?.path.hasPrefix("https://") == true
        credential.isHidden = !supportsCredential
        credential.isEnabled = supportsCredential && row?.hasCredential == false
        removeCredential.isHidden = !supportsCredential
        removeCredential.isEnabled = supportsCredential && row?.hasCredential == true
        focus.stringValue = visible(row?.title ?? "Select a repository")
        focus.toolTip = row?.path
        detail.stringValue = visible(row?.detail ?? "")
        detail.toolTip = detail.stringValue
        let items = row?.changes ?? []
        count.stringValue = results ? "New commits   ·   \(items.count) shown   ·   Up to 50 per ref" :
            "Tracking refs   ·   \(row?.refs.count ?? 0)"
        let tracking = row?.refs.joined(separator: "\n\n") ?? ""
        if let row, supportsCredential {
            // Show the exact validated URL even when several remotes share a host.
            let auth = row.hasCredential ? "One-time credential attached" : "No credential · anonymous fetch"
            let last = row.previous.map { "\nPrevious       " + $0.totals } ?? ""
            refs.string = "Destination    \(row.path)\nAuthentication \(auth)\nTransfer       \(row.range)\(last)\n\n" + tracking
        } else {
            refs.string = tracking
        }
        refs.scrollToBeginningOfDocument(nil)
        changes.deselectAll(nil)
        changes.reloadData()
        if results && !items.isEmpty {
            changes.selectRowIndexes(IndexSet(integer: 0), byExtendingSelection: false)
            changes.scrollRowToVisible(0)
        }
        updateInspect()
    }

    private func updateInspect() {
        inspect.isEnabled = mode == "results" && selected?.changes.indices.contains(changes.selectedRow) == true
    }

    @objc private func toggle(_ box: NSButton) {
        guard mode == "review", rows.indices.contains(box.tag), rows[box.tag].status == "Ready" else { return }
        onToggle(box.tag)
    }

    func numberOfRows(in tableView: NSTableView) -> Int {
        tableView == table ? rows.count : (selected?.changes.count ?? 0)
    }

    func tableViewSelectionDidChange(_ notification: Notification) {
        guard !updating else { return }
        if notification.object as? NSTableView === table {
            showSelection()
            if rows.indices.contains(table.selectedRow) { onSelect(table.selectedRow) }
        } else {
            updateInspect()
        }
    }

    func tableView(_ tableView: NSTableView, viewFor column: NSTableColumn?, row: Int) -> NSView? {
        if tableView === changes {
            guard let items = selected?.changes, items.indices.contains(row) else { return nil }
            let item = items[row]
            let text: String
            switch column?.title {
            case "Worktree / Ref": text = item.folder
            case "Subject": text = item.commit.subject
            case "Author": text = item.commit.author
            case "Commit date": text = item.commit.date
            default: text = String(item.commit.sha.prefix(10))
            }
            let field = label(text, weight: column?.title == "Worktree / Ref" ? .medium : .regular)
            if column?.title == "Commit" { field.font = .monospacedSystemFont(ofSize: 13, weight: .regular) }
            field.toolTip = [item.folder, item.commit.sha, item.commit.subject, item.commit.author].joined(separator: "\n")
            return field
        }

        let item = rows[row]
        switch column?.title {
        case "Repository / Remote":
            let group = NSStackView()
            group.distribution = .fill
            if mode == "review" {
                let box = NSButton(checkboxWithTitle: "", target: self, action: #selector(toggle(_:)))
                box.widthAnchor.constraint(equalToConstant: 20).isActive = true
                box.tag = row
                box.state = item.checked ? .on : .off
                box.isEnabled = item.canToggle(approved: FetchRow.approvedCheckouts(rows))
                if !box.isEnabled && item.status == "Ready" {
                    box.toolTip = "Uncheck another group first. Each fetch can include up to \(FetchRow.checkoutLimit) worktrees."
                }
                box.setAccessibilityLabel("Fetch tracking refs for \(item.title)")
                group.addArrangedSubview(box)
            }
            group.addArrangedSubview(lines(visible(item.title), item.source))
            group.toolTip = ([item.path] + item.checkouts.map(\.path)).joined(separator: "\n")
            return group
        case "Tracking refs":
            let other = item.refs.count > 2 ? "\(item.refs.count - 1) more refs" : (item.refs.dropFirst().first ?? "")
            let cell = lines(item.refs.first ?? "—", other)
            cell.toolTip = item.refs.joined(separator: "\n")
            return cell
        case "Status":
            if mode == "review" && item.isHTTPS && item.status == "Ready" {
                return lines(item.status, item.hasCredential ? "Credential set" : "Anonymous")
            }
            let field = label(item.status, weight: .semibold)
            switch item.status {
            case "Failed", "Unconfirmed", "Blocked": field.textColor = .systemRed
            case "Updated", "Unchanged": field.textColor = .systemGreen
            case "Fetching": field.textColor = .systemBlue
            default: break
            }
            return field
        default:
            let text: String
            if let transfer = item.transfer {
                text = transfer.totals
            } else if mode == "review" && item.status == "Ready" {
                let scope = item.isHTTPS ? (item.preview?.incremental == true ? "Incremental" : "Full if changed") : "Local"
                text = "\(scope)   ·   Refs  \(item.refs.count)"
            } else {
                text = visible(item.detail)
            }
            let cell = lines(item.time.isEmpty ? text : item.time, item.time.isEmpty ? "" : text)
            cell.toolTip = visible(item.detail)
            return cell
        }
    }

    private func lines(_ first: String, _ second: String) -> NSStackView {
        let stack = NSStackView(views: [label(first, weight: .medium),
                                        label(second, size: 12, color: .secondaryLabelColor)])
        stack.orientation = .vertical
        stack.alignment = .leading
        stack.spacing = 3
        stack.setContentHuggingPriority(.defaultLow, for: .horizontal)
        stack.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        for item in stack.arrangedSubviews { item.widthAnchor.constraint(equalTo: stack.widthAnchor).isActive = true }
        return stack
    }
}
