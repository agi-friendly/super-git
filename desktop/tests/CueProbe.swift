import AppKit

@MainActor
enum CueProbe {
    static func record(_ app: Application, into data: inout [String: Any]) {
        let panel = app.overview.panel
        let board = panel?.cues ?? app.ui.history.cues
        let table = panel?.table ?? app.ui.history.table
        data["cueEnabled"] = board.enabled
        data["cueOpen"] = app.cueSheet != nil
        data["cueStatus"] = app.cueSheet?.status.stringValue ?? ""
        data["cueCount"] = board.marked.count
        data["cueUnknown"] = board.unknown
        data["cueFocused"] = table.selectedRow
        data["cueReason"] = board.reason.stringValue
        data["cueBatches"] = board.batches
        data["cues"] = board.evidence.map { row -> [String: Any] in
            ["folder": row.item.page.location.folder, "sha": row.item.commit.sha,
             "kinds": row.kinds, "paths": row.paths, "reason": row.reason, "unknown": row.unknown]
        }
        guard board.enabled, table.numberOfSelectedRows == 1, board.evidence.indices.contains(table.selectedRow) else { return }
        let index = table.column(withIdentifier: NSUserInterfaceItemIdentifier("Cues"))
        precondition(index >= 0 && !table.tableColumns[index].isHidden)
        let text = table.view(atColumn: index, row: table.selectedRow, makeIfNecessary: true) as? NSTextField
        precondition(text?.stringValue == board.focused?.summary, "Selected cue cell is stale")
    }

    static func handle(_ action: String, in app: Application, next: () -> Void) -> Bool {
        let panel = app.overview.panel
        let board = panel?.cues ?? app.ui.history.cues
        let table = panel?.table ?? app.ui.history.table
        let parts = action.split(separator: " ", maxSplits: 1)
        let value = parts.count > 1 ? String(parts[1]) : ""
        func click(_ button: NSButton) {
            precondition(button.isEnabled, "Disabled cue control: \(action)")
            button.performClick(nil)
        }
        if let sheet = app.cueSheet {
            switch parts.first {
            case "cue-apply": click(sheet.apply)
            case "cue-cancel": click(sheet.cancel)
            case "cue-enable": click(sheet.enabled); next()
            case "cue-nokey": click(sheet.noKey); next()
            case "cue-authors": sheet.authors.stringValue = value; next()
            case "cue-subjects": sheet.subjects.stringValue = value; next()
            case "cue-repo":
                sheet.repository.selectItem(at: Int(value)!)
                sheet.repository.sendAction(sheet.repository.action!, to: sheet.repository.target)
                next()
            case "cue-paths":
                sheet.paths.string = value.replacingOccurrences(of: "\\n", with: "\n")
                sheet.textDidChange(Notification(name: NSText.didChangeNotification))
                next()
            default: fatalError("Unexpected settings action: \(action)")
            }
            return true
        }
        switch parts.first {
        case "cues": click(board.configure)
        case "cue-kind":
            board.jumpKind.selectItem(withTitle: value)
            precondition(board.jumpKind.titleOfSelectedItem == value)
            board.jumpKind.sendAction(board.jumpKind.action!, to: board.jumpKind.target)
            next()
        case "cue-pick":
            let index = Int(value)!
            precondition((0..<table.numberOfRows).contains(index))
            table.selectRowIndexes(IndexSet(integer: index), byExtendingSelection: false)
            table.scrollRowToVisible(index)
            next()
        case "cue-next", "cue-prev", "cue-enter":
            let enter = action == "cue-enter"
            let key = enter ? "\r" : (action == "cue-next" ? "]" : "[")
            let event = NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: enter ? [] : .command,
                                         timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: table.window!.windowNumber,
                                         context: nil, characters: key, charactersIgnoringModifiers: key,
                                         isARepeat: false, keyCode: enter ? 36 : (action == "cue-next" ? 30 : 33))!
            table.keyDown(with: event)
            if !enter { next() }
        default: return false
        }
        return true
    }
}
