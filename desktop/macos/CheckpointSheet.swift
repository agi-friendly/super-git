import AppKit

@MainActor
final class CheckpointSheet: NSObject, NSTableViewDataSource, NSTableViewDelegate {
    let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 1080, height: 680),
                          styleMask: [.titled, .resizable], backing: .buffered, defer: false)
    let confirm = NSButton(title: "Save Checkpoint", target: nil, action: nil)
    let acknowledge = NSButton(checkboxWithTitle: "", target: nil, action: nil)
    let forget = NSButton(title: "Forget Checkpoint", target: nil, action: nil)
    let cancel = NSButton(title: "Cancel", target: nil, action: nil)
    let table = NSTableView()
    let status = NSTextField(wrappingLabelWithString: "")
    private let details = NSTextView()
    private let canSave: Bool
    private let rows: [Row]

    private struct Row {
        let name: String
        let previous: CheckRoot?
        let current: CheckRoot?
        let change: String
    }

    init(location: Location, scope: RefScope, result: CheckResult, saved: SavedCheck?) {
        let previous = saved?.checkpoint.roots ?? []
        let current = result.current?.roots ?? []
        let replacing = saved != nil && result.state == "unverified"
        canSave = !current.isEmpty && ["unset", "current", "new", "unverified"].contains(result.state)
        rows = Self.compare(previous, current, hasSaved: saved != nil, hasCurrent: result.current != nil)
        super.init()
        window.title = "Review Checkpoint"
        window.isReleasedWhenClosed = false
        window.isRestorable = false
        window.contentMinSize = NSSize(width: 990, height: 590)
        cancel.keyEquivalent = "\u{1b}"
        forget.isHidden = saved == nil
        forget.toolTip = "Remove the local checkpoint only for this worktree and scope."
        confirm.bezelColor = replacing ? .systemOrange : .systemBlue
        if replacing { confirm.title = "Replace Checkpoint" }
        else if saved != nil { confirm.title = "Update Checkpoint" }
        acknowledge.isHidden = !canSave && saved == nil
        acknowledge.title = acknowledgment(saved: saved != nil, replacing: replacing)
        acknowledge.target = self
        acknowledge.action = #selector(updateButtons)

        let title = label("Review Checkpoint", size: 20, weight: .semibold)
        let safety = label("Local record only   ·   No Git changes or fetch", color: .secondaryLabelColor)
        let checkout = label("Worktree    " + location.title, weight: .semibold, color: .systemTeal)
        checkout.toolTip = location.path
        let scopeName = scope.kind == "head" ? "HEAD  ·  " + location.branch : (scope.name ?? scope.title)
        let view = label("Scope    " + scopeName, weight: .semibold)
        view.toolTip = scopeName
        view.isSelectable = true
        let context = line([checkout, view])
        checkout.widthAnchor.constraint(equalTo: view.widthAnchor).isActive = true
        let coverage = label("Saving marks every current tip and all its ancestors as reviewed, including earlier pages and commits hidden by filters.",
                             weight: .medium)
        let hint = label("Browsing, row selection and commit dates do not mark anything as reviewed.",
                         color: .secondaryLabelColor)
        let last = label("No saved checkpoint", color: .secondaryLabelColor)
        if let saved {
            let prefix = saved.example ? "Example checkpoint" : "Last saved"
            last.stringValue = prefix + "   " + saved.date.formatted(date: .abbreviated, time: .standard)
        }
        let count = label("\(previous.count) previous   ·   \(current.count) current", weight: .medium)
        for field in [title, last] { field.setContentHuggingPriority(.defaultLow, for: .horizontal) }

        let list = NSScrollView()
        list.hasVerticalScroller = true
        list.autohidesScrollers = true
        list.borderType = .bezelBorder
        list.setContentHuggingPriority(.defaultLow, for: .vertical)
        table.headerView = HistoryHeader(frame: NSRect(x: 0, y: 0, width: 0, height: 28))
        table.rowHeight = 40
        table.intercellSpacing = NSSize(width: 10, height: 0)
        table.allowsColumnReordering = false
        table.columnAutoresizingStyle = .uniformColumnAutoresizingStyle
        table.usesAlternatingRowBackgroundColors = true
        table.setAccessibilityLabel("Saved and current reference tips")
        for (name, width) in [("Full reference", 292), ("Change", 118), ("Previous tip", 296), ("Current tip", 296)] {
            let column = NSTableColumn(identifier: NSUserInterfaceItemIdentifier(name))
            column.title = name
            column.width = CGFloat(width)
            column.minWidth = name == "Full reference" ? 190 : CGFloat(width)
            column.resizingMask = name == "Full reference" ? .autoresizingMask : []
            table.addTableColumn(column)
        }
        table.dataSource = self
        table.delegate = self
        list.documentView = table

        let evidence = NSScrollView()
        evidence.heightAnchor.constraint(equalToConstant: 102).isActive = true
        evidence.hasVerticalScroller = true
        evidence.autohidesScrollers = true
        evidence.borderType = .bezelBorder
        details.isEditable = false
        details.isRichText = false
        details.isSelectable = true
        details.font = .monospacedSystemFont(ofSize: 12, weight: .regular)
        details.autoresizingMask = [.width]
        details.textContainer?.widthTracksTextView = true
        details.textContainerInset = NSSize(width: 6, height: 7)
        details.setAccessibilityLabel("Selected reference, full object IDs and commit IDs")
        evidence.documentView = details

        status.maximumNumberOfLines = 2
        status.isSelectable = true
        status.heightAnchor.constraint(equalToConstant: 34).isActive = true
        status.lineBreakMode = .byTruncatingTail
        status.stringValue = statusText(result)
        status.toolTip = status.stringValue
        status.textColor = replacing || !canSave ? .systemOrange : .secondaryLabelColor
        let actions = line([forget, NSView(), cancel, confirm])
        let content = Surface()
        content.orientation = .vertical
        content.alignment = .leading
        content.distribution = .fill
        content.spacing = 10
        content.edgeInsets = NSEdgeInsets(top: 16, left: 18, bottom: 16, right: 18)
        let items: [NSView] = [line([title, safety]), context, coverage, hint, line([last, count]),
                               list, evidence, status, acknowledge, actions]
        for item in items {
            content.addArrangedSubview(item)
            item.widthAnchor.constraint(equalTo: content.widthAnchor, constant: -36).isActive = true
        }
        window.contentView = content
        window.setContentSize(NSSize(width: 1080, height: 680))
        window.initialFirstResponder = table
        window.contentView?.layoutSubtreeIfNeeded()
        if !rows.isEmpty { table.selectRowIndexes(IndexSet(integer: 0), byExtendingSelection: false) }
        showSelection()
        setBusy(false)
    }

    private func line(_ items: [NSView]) -> NSStackView {
        let stack = NSStackView(views: items)
        stack.distribution = .fill
        stack.spacing = 12
        return stack
    }

    private static func compare(_ previous: [CheckRoot], _ current: [CheckRoot],
                                hasSaved: Bool, hasCurrent: Bool) -> [Row] {
        // Ref names are byte identities. Matching on a short label or SHA
        // would conflate distinct branches and tags pointing at one commit.
        var old = [Data: CheckRoot]()
        var result = [Row]()
        for root in previous {
            if let extra = old.updateValue(root, forKey: Data(root.name.utf8)) {
                result.append(Row(name: extra.name, previous: extra, current: nil, change: "Duplicate saved"))
            }
        }
        for root in current {
            let prior = old.removeValue(forKey: Data(root.name.utf8))
            let change: String
            if let prior {
                if prior.tip != root.tip { change = "Tip changed" }
                else if prior.object != root.object { change = "Object changed" }
                else if prior.symbolic.map({ Data($0.utf8) }) != root.symbolic.map({ Data($0.utf8) }) {
                    change = "Alias changed"
                } else { change = "Unchanged" }
            } else {
                change = hasSaved ? "Added" : "First save"
            }
            result.append(Row(name: root.name, previous: prior, current: root, change: change))
        }
        // A failed lookup is not evidence that a reference was removed.
        for root in old.values {
            result.append(Row(name: root.name, previous: root, current: nil,
                              change: hasCurrent ? "Removed" : "Unavailable"))
        }
        return result.sorted { left, right in
            if (left.change == "Unchanged") != (right.change == "Unchanged") { return left.change != "Unchanged" }
            return left.name.utf8.lexicographicallyPrecedes(right.name.utf8)
        }
    }

    private func acknowledgment(saved: Bool, replacing: Bool) -> String {
        if !canSave { return "I understand that Forget removes the saved checkpoint for this scope." }
        if replacing { return "I understand that Replace overwrites the unverified checkpoint and Forget removes it." }
        if saved { return "I understand that Update marks the complete history above as reviewed and Forget removes the checkpoint." }
        return "I have reviewed the full history reachable from these tips."
    }

    private func statusText(_ result: CheckResult) -> String {
        switch result.state {
        case "empty": return "This scope has no commit tips to save."
        case "unverified":
            let issue = result.reason ?? "Could not verify the previous checkpoint."
            return issue + (canSave ? " Review the current tips before replacing the checkpoint." : " Saving is unavailable.")
        case "current": return "No new reachable commits since the saved checkpoint."
        case "new":
            let count = result.newIds.count
            let total = count == 1 ? "1 newly reachable commit" : "\(count) newly reachable commits"
            return total + ". The current tips will replace the previous checkpoint."
        case "unset": return "This will be the first checkpoint for this worktree and scope."
        default: return "The current scope could not be verified. Reload the history before saving."
        }
    }

    func message(_ text: String) {
        status.stringValue = text
        status.toolTip = text
        status.textColor = .systemOrange
        acknowledge.state = .off
        updateButtons()
    }

    func setBusy(_ busy: Bool) {
        cancel.isEnabled = !busy
        acknowledge.isEnabled = !busy && (canSave || !forget.isHidden)
        if busy { acknowledge.state = .off }
        updateButtons()
    }

    @objc private func updateButtons() {
        let accepted = acknowledge.isEnabled && acknowledge.state == .on
        confirm.isEnabled = accepted && canSave
        forget.isEnabled = accepted && !forget.isHidden
    }

    func numberOfRows(in tableView: NSTableView) -> Int { rows.count }
    func tableViewSelectionDidChange(_ notification: Notification) { showSelection() }

    private func showSelection() {
        guard rows.indices.contains(table.selectedRow) else {
            details.string = rows.isEmpty ? "No commit tips available." : "Choose a reference to compare its full IDs."
            return
        }
        let row = rows[table.selectedRow]
        var lines = [row.name]
        for (title, root) in [("Previous", row.previous), ("Current ", row.current)] {
            lines.append(title + "   commit   " + (root?.tip ?? "—"))
            if let root {
                if root.object != root.tip { lines.append(title + "   object   " + root.object) }
                if let alias = root.symbolic { lines.append(title + "   alias    " + alias) }
            }
        }
        details.string = lines.joined(separator: "\n")
        details.scrollToBeginningOfDocument(nil)
    }

    func tableView(_ tableView: NSTableView, viewFor column: NSTableColumn?, row: Int) -> NSView? {
        let entry = rows[row]
        switch column?.title {
        case "Full reference":
            let name = label(entry.name, weight: .medium)
            name.toolTip = entry.name
            return name
        case "Change":
            let state = label(entry.change, size: 12, weight: .medium)
            if entry.change == "Removed" || entry.change == "Unavailable" { state.textColor = .systemOrange }
            if entry.change == "Removed" { state.toolTip = "This ref is no longer included in the current scope." }
            return state
        default:
            let root = column?.title == "Previous tip" ? entry.previous : entry.current
            let sha = root?.tip ?? "—"
            let text = sha.count > 40 ? String(sha.prefix(32)) + "\n" + sha.dropFirst(32) : sha
            let field = NSTextField(wrappingLabelWithString: text)
            field.font = .monospacedSystemFont(ofSize: 11.5, weight: .regular)
            field.maximumNumberOfLines = 2
            field.toolTip = sha
            field.setAccessibilityLabel(sha)
            return field
        }
    }
}
