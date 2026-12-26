import AppKit

private final class ReferenceTable: NSTableView {
    var openSelection: () -> Void = {}

    override func keyDown(with event: NSEvent) {
        if event.keyCode == 36 || event.keyCode == 76 {
            openSelection()
        } else {
            super.keyDown(with: event)
        }
    }
}

@MainActor
final class ReferencePicker: NSObject, NSTableViewDelegate, NSTableViewDataSource, NSSearchFieldDelegate {
    let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 1060, height: 712),
                          styleMask: [.titled, .resizable], backing: .buffered, defer: false)
    let search = NSSearchField()
    let kind = NSSegmentedControl(labels: ["All refs", "Local", "Remote", "Tags"],
                                  trackingMode: .selectOne, target: nil, action: nil)
    let table: NSTableView = ReferenceTable()
    let close = NSButton(title: "Close", target: nil, action: nil)
    let open = NSButton(title: "Open Log", target: nil, action: nil)
    let note = NSTextField(wrappingLabelWithString: "")
    var onOpen: () -> Void = {}
    private(set) var matches = [Reference]()
    var selected: Reference? {
        matches.indices.contains(table.selectedRow) ? matches[table.selectedRow] : nil
    }

    private let refs: [Reference]
    private let searchable: [String]
    private let checkedOut: String
    private let count = label("", weight: .medium, color: .secondaryLabelColor)
    private let fullName = label("", size: 14, weight: .semibold)
    private let object = label("")
    private let tip = label("")
    private let clock: DateFormatter = {
        let format = DateFormatter()
        format.dateFormat = "yyyy-MM-dd HH:mm"
        return format
    }()

    init(refs: [Reference], selected: RefScope?, checkout: Location) {
        self.refs = refs.sorted { left, right in
            if left.timestamp == right.timestamp {
                if (left.symbolic == nil) != (right.symbolic == nil) { return left.symbolic == nil }
                return left.name.utf8.lexicographicallyPrecedes(right.name.utf8)
            }
            return (left.timestamp ?? Int64.min) > (right.timestamp ?? Int64.min)
        }
        // Build the search text once so typing does not repeat normalization
        // or touch Git. Keep the original bytes for ref identity and opening.
        searchable = self.refs.map { ref in
            [ref.name, ref.subject, ref.object, ref.tip ?? ""].joined(separator: "\n").lowercased()
        }
        checkedOut = "refs/heads/" + checkout.branch
        super.init()
        window.title = "Browse References"
        window.isReleasedWhenClosed = false
        window.isRestorable = false
        window.contentMinSize = NSSize(width: 940, height: 520)
        let title = label("Browse References", size: 20, weight: .semibold)
        let branch = label("Checked out    " + checkout.title, weight: .semibold, color: .systemTeal)
        branch.toolTip = checkout.path
        let viewing = selected?.name ?? (selected == nil ? "HEAD" : "All commits")
        let scope = label("Viewing    " + viewing, weight: .medium)
        scope.toolTip = scope.stringValue
        scope.isSelectable = true
        scope.alignment = .right
        let context = line([branch, scope])
        branch.widthAnchor.constraint(equalTo: scope.widthAnchor).isActive = true
        close.keyEquivalent = "\u{1b}"
        open.bezelColor = .systemBlue
        open.toolTip = "Open the selected reference in history   ↩"
        search.placeholderString = "Search ref name, subject or object ID"
        search.setAccessibilityLabel("Search references")
        search.sendsSearchStringImmediately = true
        search.delegate = self
        search.target = self
        search.action = #selector(filter)
        kind.selectedSegment = 0
        kind.setAccessibilityLabel("Reference type")
        kind.setToolTip("Remote-tracking branches already stored locally", forSegment: 2)
        kind.target = self
        kind.action = #selector(filter)
        kind.widthAnchor.constraint(equalToConstant: 310).isActive = true
        for item in [search, title] as [NSView] {
            item.setContentHuggingPriority(.defaultLow, for: .horizontal)
        }
        for field in [fullName, object, tip, note] { field.isSelectable = true }
        for field in [object, tip] { field.font = .monospacedSystemFont(ofSize: 13, weight: .regular) }
        note.maximumNumberOfLines = 2
        note.heightAnchor.constraint(equalToConstant: 34).isActive = true
        let hint = label("Local history only. Opening a log never switches branches or fetches from a remote.",
                         size: 12, color: .secondaryLabelColor)
        hint.setContentHuggingPriority(.defaultLow, for: .horizontal)
        let content = Surface()
        content.orientation = .vertical
        content.alignment = .leading
        content.distribution = .fill
        content.spacing = 10
        content.edgeInsets = NSEdgeInsets(top: 16, left: 18, bottom: 16, right: 18)
        let items: [NSView] = [line([title, count]), context, line([search, kind]),
                               historyList(), fullName, object, tip, note, line([hint, close, open])]
        for item in items {
            content.addArrangedSubview(item)
            item.widthAnchor.constraint(equalTo: content.widthAnchor, constant: -36).isActive = true
        }
        window.contentView = content
        window.setContentSize(NSSize(width: 1060, height: 712))
        window.initialFirstResponder = search
        window.contentView?.layoutSubtreeIfNeeded()
        show(self.refs, preferred: selected?.name ?? checkedOut, requireMatch: selected?.name != nil)
    }

    private func line(_ views: [NSView]) -> NSStackView {
        let stack = NSStackView(views: views)
        stack.distribution = .fill
        stack.spacing = 12
        return stack
    }

    private func historyList() -> NSScrollView {
        table.headerView = HistoryHeader(frame: NSRect(x: 0, y: 0, width: 0, height: 28))
        table.rowHeight = 32
        table.intercellSpacing = NSSize(width: 10, height: 0)
        table.usesAlternatingRowBackgroundColors = true
        table.allowsColumnReordering = false
        table.columnAutoresizingStyle = .uniformColumnAutoresizingStyle
        table.setAccessibilityLabel("References by most recent date")
        let columns = [("Type", 135), ("Name", 222), ("Tip", 102), ("Date", 134), ("Subject", 360)]
        for (title, width) in columns {
            let column = NSTableColumn(identifier: NSUserInterfaceItemIdentifier(title))
            column.title = title
            column.width = CGFloat(width)
            column.minWidth = title == "Subject" ? 180 : CGFloat(width)
            column.resizingMask = title == "Subject" ? .autoresizingMask : []
            table.addTableColumn(column)
        }
        table.delegate = self
        table.dataSource = self
        table.target = self
        table.doubleAction = #selector(doubleClick)
        (table as? ReferenceTable)?.openSelection = { [weak self] in self?.openSelection() }
        let scroll = NSScrollView()
        scroll.hasVerticalScroller = true
        scroll.autohidesScrollers = true
        scroll.borderType = .bezelBorder
        scroll.documentView = table
        scroll.setContentHuggingPriority(.defaultLow, for: .vertical)
        return scroll
    }

    @objc private func filter() {
        let query = search.stringValue.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        let types = ["", "local", "remote", "tag"]
        guard types.indices.contains(kind.selectedSegment) else { return }
        let type = types[kind.selectedSegment]
        let filtered = refs.indices.compactMap { index -> Reference? in
            let ref = refs[index]
            guard type.isEmpty || type == ref.kind else { return nil }
            return query.isEmpty || searchable[index].contains(query) ? ref : nil
        }
        show(filtered, preferred: selected?.name ?? checkedOut)
    }

    private func show(_ list: [Reference], preferred: String, requireMatch: Bool = false) {
        // Local branches, remote-tracking branches and tags can share a short
        // name. Keep selection by the exact bytes of the fully qualified ref.
        let previous = list.firstIndex { $0.name.utf8.elementsEqual(preferred.utf8) }
        table.deselectAll(nil)
        matches = list
        count.stringValue = "\(matches.count) of \(refs.count) refs   ·   Newest first"
        table.reloadData()
        if !matches.isEmpty && (!requireMatch || previous != nil) {
            let row = previous ?? 0
            table.selectRowIndexes(IndexSet(integer: row), byExtendingSelection: false)
            table.layoutSubtreeIfNeeded()
            table.scroll(.zero)
            table.scrollRowToVisible(row)
        }
        updateSelection()
    }

    private func updateSelection() {
        open.isEnabled = selected?.tip != nil
        note.textColor = open.isEnabled ? .secondaryLabelColor : .systemOrange
        guard let ref = selected else {
            fullName.stringValue = matches.isEmpty ? "No matching refs" : "Select a reference"
            fullName.toolTip = nil
            object.stringValue = ""
            tip.stringValue = ""
            if kind.selectedSegment == 2 && !refs.contains(where: { $0.kind == "remote" }) {
                note.stringValue = "No remote-tracking refs are stored locally. Review a fetch in Space Overview to update them."
            } else if refs.isEmpty {
                note.stringValue = "No branches or tags are available locally yet."
            } else if matches.isEmpty {
                note.stringValue = "Try another name, subject or SHA, or choose All refs."
            } else {
                note.stringValue = "The previously viewed ref may have disappeared. Select the intended ref explicitly."
            }
            return
        }
        fullName.stringValue = ref.name
        fullName.toolTip = ref.name
        object.stringValue = "Object    " + ref.object
        tip.stringValue = "Commit    " + (ref.tip ?? "Unavailable")
        if ref.tip == nil {
            note.stringValue = "This reference does not resolve to a local commit. Choose another reference to view history."
        } else if let alias = ref.symbolic {
            note.stringValue = "Symbolic alias for " + alias
        } else if ref.kind == "tag" && ref.tip != ref.object {
            note.stringValue = "Annotated tag. History starts at the commit the tag points to."
        } else if ref.kind == "remote" {
            note.stringValue = "Remote-tracking history reflects the local copy. The remote may have changed."
        } else {
            note.stringValue = "Return or double-click opens the selected history."
        }
    }

    private func openSelection() {
        if open.isEnabled && selected?.tip != nil { onOpen() }
    }

    @objc private func doubleClick() {
        guard table.clickedRow >= 0, table.clickedRow == table.selectedRow else { return }
        openSelection()
    }

    func control(_ control: NSControl, textView: NSTextView, doCommandBy selector: Selector) -> Bool {
        guard !textView.hasMarkedText() else { return false }
        if selector == #selector(NSResponder.insertNewline(_:)) {
            openSelection()
            return true
        }
        if selector == #selector(NSResponder.moveDown(_:)), !matches.isEmpty {
            window.makeFirstResponder(table)
            return true
        }
        return false
    }

    func tableViewSelectionDidChange(_ notification: Notification) { updateSelection() }
    func numberOfRows(in tableView: NSTableView) -> Int { matches.count }

    func tableView(_ tableView: NSTableView, viewFor column: NSTableColumn?, row: Int) -> NSView? {
        let ref = matches[row]
        let current = ref.name.utf8.elementsEqual(checkedOut.utf8)
        let subject = ref.subject.contains("://") ? ref.subject.replacingOccurrences(
            of: #"(?i)\b[a-z][a-z0-9+.-]*://\S+"#, with: "[URL]", options: .regularExpression
        ) : ref.subject
        let text: String
        switch column?.title {
        case "Type":
            switch ref.kind {
            case "local": text = current ? "Local  ·  Current" : (ref.symbolic == nil ? "Local" : "Local  ·  Alias")
            case "remote": text = ref.symbolic == nil ? "Remote" : "Remote  ·  Alias"
            case "tag": text = ref.tip == nil ? "Tag  ·  Unsupported" : (ref.tip == ref.object ? "Tag" : "Tag  ·  Annotated")
            default: text = "Unknown"
            }
        case "Name": text = ref.shortName
        case "Tip": text = ref.tip.map { String($0.prefix(10)) } ?? "—"
        case "Date": text = ref.timestamp.map { clock.string(from: Date(timeIntervalSince1970: TimeInterval($0))) } ?? "—"
        default: text = subject
        }
        let field = label(text, weight: current ? .semibold : .regular)
        if current && column?.title == "Type" { field.textColor = .systemTeal }
        if ref.tip == nil { field.textColor = .secondaryLabelColor }
        if column?.title == "Tip" { field.font = .monospacedSystemFont(ofSize: 12, weight: .regular) }
        field.toolTip = [ref.name, ref.object, subject].joined(separator: "\n")
        return field
    }
}
