import AppKit

@MainActor
enum FilesProbe {
    static func record(_ app: Application, into info: inout [String: Any]) {
        guard let panel = app.filesViewer else { return }
        let width = panel.window.contentView!.bounds.width
        precondition(panel.preview.enclosingScrollView!.bounds.width > width / 2, "Snapshot pane collapsed")
        precondition(panel.up.frame.width < 120, "Folder navigation collapsed")
        if !panel.revisions.isEmpty {
            precondition(panel.diff.frame.width < 160, "History title collapsed")
            let lastColumn = panel.history.rect(ofColumn: panel.history.numberOfColumns - 1)
            precondition(lastColumn.maxX <= panel.history.visibleRect.maxX + 1, "Parent comparison columns clipped")
        }
        let history = try! JSONSerialization.jsonObject(with: JSONEncoder().encode(panel.revisions))
        info["fileView"] = [
            "sha": panel.query.selection ?? "",
            "source": panel.fromHead ? "HEAD" : "Selected commit",
            "checkout": panel.query.path,
            "scope": panel.query.scope.key,
            "heading": panel.heading.stringValue,
            "directory": panel.directory,
            "entries": panel.rows.map(\.name),
            "selected": panel.selection?.name ?? "",
            "preview": panel.preview.string,
            "status": panel.status.stringValue,
            "readOnly": !panel.preview.isEditable,
            "history": history,
        ] as [String: Any]
    }

    static func handle(_ action: String, in app: Application, next: () -> Void) -> Bool {
        guard let panel = app.filesViewer, action.hasPrefix("files-") else { return false }
        let command = String(action.prefix { $0 != "~" })
        func pressReturn(_ table: NSTableView) {
            precondition(table.isEnabled && table.selectedRow >= 0)
            panel.window.makeFirstResponder(table)
            let event = NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: [],
                                         timestamp: ProcessInfo.processInfo.systemUptime,
                                         windowNumber: panel.window.windowNumber, context: nil,
                                         characters: "\r", charactersIgnoringModifiers: "\r",
                                         isARepeat: false, keyCode: 36)!
            table.keyDown(with: event)
        }
        func click(_ button: NSButton) {
            precondition(button.isEnabled && !button.isHidden, "Unavailable Files action: " + action)
            button.performClick(nil)
        }
        switch command {
        case "files-history": click(panel.changes)
        case "files-up": click(panel.up)
        case "files-close":
            panel.window.close()
            precondition(app.filesViewer == nil)
            next()
            return true
        default:
            if command.hasPrefix("files-diff-") {
                let index = Int(command.dropFirst("files-diff-".count))!
                precondition(panel.revisions.indices.contains(index))
                panel.history.selectRowIndexes(IndexSet(integer: index), byExtendingSelection: false)
                click(panel.diff)
            } else if command.hasPrefix("files-pick-") || command.hasPrefix("files-show-") {
                let wanted = String(command.dropFirst("files-show-".count))
                let matches = panel.rows.indices.filter { panel.rows[$0].name == wanted }
                precondition(matches.count == 1, "Missing or ambiguous fixture path: " + wanted)
                let index = matches[0]
                panel.tree.selectRowIndexes(IndexSet(integer: index), byExtendingSelection: false)
                panel.tree.scrollRowToVisible(index)
                if command.hasPrefix("files-pick-") {
                    next()
                    return true
                }
                pressReturn(panel.tree)
            } else { return false }
        }
        precondition(panel.pending, "Files action did not start a read: " + action)
        return true
    }
}
