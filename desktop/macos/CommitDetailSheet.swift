import AppKit

@MainActor
final class CommitDetailSheet: NSObject, NSTableViewDataSource, NSTableViewDelegate {
    let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 1020, height: 710),
                          styleMask: [.titled, .resizable], backing: .buffered, defer: false)
    let close = NSButton(title: "Close", target: nil, action: nil)
    let table = NSTableView()
    let search = NSSearchField()
    let messageText = NSTextView()
    let diffText = NSTextView()
    let sha = label("")
    let verification = label("", weight: .semibold)
    let comparison = label("", weight: .medium)
    let fileCount = label("", weight: .semibold)
    private let detail: CommitDetail
    private let onClose: () -> Void
    private var rows = [Int]()
    private var headers = [NSRange]()

    private var selectedIndex: Int? {
        rows.indices.contains(table.selectedRow) ? rows[table.selectedRow] : nil
    }

    var selectedPath: String? { selectedIndex.map { detail.files[$0].path } }

    init(detail: CommitDetail, location: Location, onClose: @escaping () -> Void) {
        self.detail = detail
        self.onClose = onClose
        super.init()

        window.title = detail.subject.isEmpty ? "Commit details" : detail.subject
        window.isReleasedWhenClosed = false
        window.isRestorable = false
        window.contentMinSize = NSSize(width: 880, height: 560)

        // A historical commit may no longer be on the checkout's current branch.
        let source = location.name == location.folder ? location.name : "\(location.name) / \(location.folder)"
        let repository = label(source + "    ·    " + location.shortIdentity, weight: .medium)
        repository.setContentHuggingPriority(.defaultLow, for: .horizontal)
        verification.stringValue = detail.verified ? "Receipt verified" : "Git object only"
        verification.textColor = detail.verified ? .systemTeal : .secondaryLabelColor
        verification.setContentCompressionResistancePriority(.required, for: .horizontal)
        let heading = line([label("Commit details", size: 20, weight: .semibold), repository, verification])

        let author = label(detail.author, weight: .medium)
        let date = label(detail.date, color: .secondaryLabelColor)
        let tree = label(detail.tree)
        let parents = label(detail.parents.isEmpty ? "None (root commit)" : detail.parents.joined(separator: "   "))
        sha.stringValue = detail.sha
        for field in [sha, tree, parents] {
            field.font = .monospacedSystemFont(ofSize: 12, weight: .regular)
        }
        for field in [sha, tree] {
            field.setContentCompressionResistancePriority(.required, for: .horizontal)
        }
        for field in [sha, tree, parents, author, date, repository] {
            field.isSelectable = true
            field.toolTip = field.stringValue
        }
        for field in [sha, tree, parents] {
            field.setContentHuggingPriority(.defaultLow, for: .horizontal)
        }
        let message = textBox(messageText, name: "Full commit message")
        message.heightAnchor.constraint(equalToConstant: 90).isActive = true
        messageText.string = detail.message
        if !detail.message.isEmpty {
            let subject = (detail.message as NSString).lineRange(for: NSRange(location: 0, length: 0))
            messageText.textStorage?.addAttribute(.font, value: NSFont.systemFont(ofSize: 15, weight: .semibold),
                                                  range: subject)
        }

        let sidebarWidth: CGFloat = 290
        let files = fileList()
        let patch = textBox(diffText, name: "Commit patch")
        renderPatch()
        let body = line([files, patch])
        files.widthAnchor.constraint(equalToConstant: sidebarWidth).isActive = true
        files.heightAnchor.constraint(equalTo: body.heightAnchor).isActive = true
        patch.heightAnchor.constraint(equalTo: body.heightAnchor).isActive = true
        search.placeholderString = "Filter changed files"
        search.setAccessibilityLabel("Filter changed files by path")
        search.sendsSearchStringImmediately = true
        search.target = self
        search.action = #selector(filterFiles)
        search.widthAnchor.constraint(equalToConstant: sidebarWidth).isActive = true
        switch detail.parents.count {
        case 0: comparison.stringValue = "Root commit   ·   Empty tree → Commit"
        case 1: comparison.stringValue = "Parent → Commit"
        default: comparison.stringValue = "Merge   ·   First parent → Commit"
        }
        close.target = self
        close.action = #selector(dismiss)
        close.keyEquivalent = "\u{1b}"
        let instruction: String
        if detail.files.isEmpty {
            instruction = "No files changed in this comparison."
        } else if headers.isEmpty {
            instruction = "The patch is shown in full. File navigation is unavailable."
        } else {
            instruction = "Select a file to locate its changes in the full patch."
        }
        let hint = label("Read only   ·   " + instruction, color: .secondaryLabelColor)
        let content = Surface()
        content.orientation = .vertical
        content.distribution = .fill
        content.alignment = .leading
        content.spacing = 10
        content.edgeInsets = NSEdgeInsets(top: 18, left: 20, bottom: 16, right: 20)
        let items = [
            heading, metadata("Commit", sha, trailing: [date]), metadata("Tree", tree, trailing: [author]),
            metadata("Parents", parents), message, line([search, comparison, NSView(), fileCount]),
            body, line([hint, NSView(), close]),
        ]
        for item in items {
            content.addArrangedSubview(item)
            item.widthAnchor.constraint(equalTo: content.widthAnchor, constant: -40).isActive = true
        }
        window.contentView = content
        window.setContentSize(NSSize(width: 1020, height: 710))
        window.initialFirstResponder = search
        filterFiles()
    }

    private func line(_ items: [NSView]) -> NSStackView {
        let stack = NSStackView(views: items)
        stack.orientation = .horizontal
        stack.distribution = .fill
        stack.alignment = .centerY
        stack.spacing = 12
        stack.detachesHiddenViews = false
        return stack
    }

    private func metadata(_ caption: String, _ field: NSTextField, trailing: [NSView] = []) -> NSStackView {
        let heading = label(caption, size: 12, weight: .medium, color: .secondaryLabelColor)
        heading.widthAnchor.constraint(equalToConstant: 60).isActive = true
        field.setAccessibilityLabel(caption)
        return line([heading, field] + trailing)
    }

    private func fileList() -> NSScrollView {
        let list = NSScrollView()
        list.hasVerticalScroller = true
        list.autohidesScrollers = true
        list.borderType = .bezelBorder
        table.headerView = nil
        let column = NSTableColumn(identifier: NSUserInterfaceItemIdentifier("File"))
        column.resizingMask = .autoresizingMask
        table.addTableColumn(column)
        table.columnAutoresizingStyle = .uniformColumnAutoresizingStyle
        table.rowHeight = 31
        table.usesAlternatingRowBackgroundColors = true
        table.setAccessibilityLabel("Changed files")
        table.dataSource = self
        table.delegate = self
        list.documentView = table
        return list
    }

    private func textBox(_ text: NSTextView, name: String) -> NSScrollView {
        let scroll = NSScrollView()
        scroll.hasVerticalScroller = true
        scroll.autohidesScrollers = true
        scroll.borderType = .bezelBorder
        text.isEditable = false
        text.isSelectable = true
        text.isVerticallyResizable = true
        text.isHorizontallyResizable = false
        text.autoresizingMask = [.width]
        text.textContainer?.widthTracksTextView = true
        text.textContainerInset = NSSize(width: 6, height: 8)
        text.font = .systemFont(ofSize: 13)
        text.setAccessibilityLabel(name)
        scroll.documentView = text
        return scroll
    }

    private func renderPatch() {
        let patch = NSMutableAttributedString(string: detail.patch, attributes: [
            .font: NSFont.monospacedSystemFont(ofSize: 12, weight: .regular),
            .foregroundColor: NSColor.labelColor,
        ])
        // Both the file list and the patch come from one Git walk. Keep the
        // original offsets even when filtering or displaying quoted filenames.
        let text = patch.string as NSString
        var sections = [NSRange]()
        var start = 0
        while start < text.length {
            // Git records use LF. A Unicode line separator inside file content
            // must not create an apparent patch header.
            let rest = NSRange(location: start, length: text.length - start)
            let end = text.range(of: "\n", options: .literal, range: rest)
            let line = end.location == NSNotFound ? rest : NSRange(location: start, length: NSMaxRange(end) - start)
            let value = text.substring(with: line)
            if value.hasPrefix("diff --git ") {
                sections.append(line)
                patch.addAttribute(.font, value: NSFont.monospacedSystemFont(ofSize: 12, weight: .bold), range: line)
            } else if value.hasPrefix("@@") {
                patch.addAttribute(.foregroundColor, value: NSColor.systemBlue, range: line)
            } else if value.hasPrefix("+") || value.hasPrefix("-") {
                let color: NSColor = value.hasPrefix("+") ? .systemGreen : .systemRed
                patch.addAttribute(.backgroundColor, value: color.withAlphaComponent(0.16), range: line)
            }
            start = NSMaxRange(line)
        }
        diffText.textStorage?.setAttributedString(patch)
        // Git emits a deletion and an addition for one type change. If the
        // sections disagree with the file list, never jump to a guessed file.
        let expected = detail.files.reduce(0) { $0 + ($1.status == "T" ? 2 : 1) }
        if sections.count == expected {
            var offset = 0
            for file in detail.files {
                headers.append(sections[offset])
                offset += file.status == "T" ? 2 : 1
            }
        }
    }

    // Keep the complete file list available. A path cue only chooses
    // where to start reading this commit's independently verified patch.
    func focus(path: String?) {
        guard let path, let row = rows.firstIndex(where: { detail.files[$0].path.utf8.elementsEqual(path.utf8) }) else { return }
        table.selectRowIndexes(IndexSet(integer: row), byExtendingSelection: false)
        table.scrollRowToVisible(row)
        revealFile()
    }

    @objc private func filterFiles() {
        let previous = selectedIndex
        let query = search.stringValue
        rows = detail.files.indices.filter { query.isEmpty || detail.files[$0].path.localizedCaseInsensitiveContains(query) }
        let noun = rows.count == 1 ? "file" : "files"
        fileCount.stringValue = query.isEmpty ? "\(rows.count) changed \(noun)" : "\(rows.count) of \(detail.files.count) shown"
        table.reloadData()
        guard !rows.isEmpty else { return }
        let row = rows.firstIndex(where: { $0 == previous }) ?? 0
        table.selectRowIndexes(IndexSet(integer: row), byExtendingSelection: false)
        table.scrollRowToVisible(row)
        revealFile()
    }

    func tableViewSelectionDidChange(_ notification: Notification) { revealFile() }

    private func revealFile() {
        guard let index = selectedIndex, headers.indices.contains(index) else { return }
        let header = headers[index]
        diffText.setSelectedRange(NSRange(location: header.location, length: 0))
        diffText.scrollRangeToVisible(header)
        if let layout = diffText.layoutManager, let container = diffText.textContainer {
            let glyphs = layout.glyphRange(forCharacterRange: header, actualCharacterRange: nil)
            let rect = layout.boundingRect(forGlyphRange: glyphs, in: container)
            diffText.scroll(NSPoint(x: 0, y: rect.minY))
        }
    }

    func numberOfRows(in tableView: NSTableView) -> Int { rows.count }

    func tableView(_ tableView: NSTableView, viewFor column: NSTableColumn?, row: Int) -> NSView? {
        let file = detail.files[rows[row]]
        let names = ["A": "Added", "D": "Deleted", "M": "Edited", "T": "Type"]
        let badge = label(names[file.status] ?? file.status, size: 12, weight: .semibold)
        badge.widthAnchor.constraint(equalToConstant: 54).isActive = true
        let name = file.path.rangeOfCharacter(from: .controlCharacters) == nil ? file.path : file.path.debugDescription
        let path = label(name)
        path.setContentHuggingPriority(.defaultLow, for: .horizontal)
        let cell = line([badge, path])
        cell.edgeInsets = NSEdgeInsets(top: 0, left: 6, bottom: 0, right: 6)
        cell.toolTip = name
        return cell
    }

    @objc private func dismiss() { onClose() }
}
