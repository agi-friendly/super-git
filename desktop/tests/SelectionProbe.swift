import AppKit

// Only linked into the offscreen driver. No event is posted to the system,
// and the text responder and the table share only a unique test pasteboard.
@MainActor
enum SelectionProbe {
    static let testing = ProcessInfo.processInfo.environment["SELECTION_PROBE"] == "1"
    private static var items = [String: Bool]()
    private static var focus = ""

    static func record(_ app: Application, into info: inout [String: Any]) {
        let ui = app.ui
        info["selectedRows"] = Array(ui.history.table.selectedRowIndexes)
        info["fetchEnabled"] = ui.fetch.isEnabled
        info["fetchTip"] = ui.fetch.toolTip ?? ""
        guard testing else { return }
        info["clipboard"] = LogCopy.testBoard.string(forType: .string) ?? ""
        info["changeCount"] = LogCopy.testBoard.changeCount
        info["columns"] = ui.history.textColumns
        info["logSubject"] = ui.subject.stringValue
        info["logDetails"] = ui.details.stringValue
        info["logInspect"] = ui.inspect.isEnabled
        info["logMark"] = ui.mark.isEnabled
        info["logCopy"] = ui.copyRows.isEnabled
        info["logMenu"] = items
        info["copyFocus"] = focus
        info["rowPaths"] = ui.history.entries.map(\.source.path)
        info["identities"] = ui.history.entries.map { [$0.source.family, $0.source.instance ?? "", $0.source.gitDir] }
        info["visibleText"] = ui.history.table.selectedRowIndexes.map { row in
            ui.history.table.tableColumns.enumerated().compactMap { index, column -> String? in
                guard !column.isHidden, column.title != "Graph" else { return nil }
                let view = ui.history.table.view(atColumn: index, row: row, makeIfNecessary: true)
                if let cell = view as? NSTableCellView { return cell.textField!.stringValue }
                return (view as! NSTextField).stringValue
            }
        }
    }

    private static func key(_ code: UInt16, _ flags: NSEvent.ModifierFlags, in window: NSWindow) -> NSEvent {
        let character = code == 8 ? "c" : String(UnicodeScalar(code == 125 ? NSDownArrowFunctionKey : NSUpArrowFunctionKey)!)
        return NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: flags,
                                timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
                                context: nil, characters: character, charactersIgnoringModifiers: character,
                                isARepeat: false, keyCode: code)!
    }

    private static func click(_ index: Int, _ flags: NSEvent.ModifierFlags, in table: LogTableView,
                              context: Bool = false) -> NSMenu? {
        precondition((0..<table.numberOfRows).contains(index))
        table.scrollRowToVisible(index)
        table.layoutSubtreeIfNeeded()
        let rect = table.rect(ofRow: index)
        let point = table.convert(NSPoint(x: table.visibleRect.minX + 100, y: rect.midY), to: nil)
        func event(_ type: NSEvent.EventType) -> NSEvent {
            NSEvent.mouseEvent(with: type, location: point, modifierFlags: flags,
                               timestamp: ProcessInfo.processInfo.systemUptime,
                               windowNumber: table.window!.windowNumber, context: nil, eventNumber: 0,
                               clickCount: 1, pressure: 1)!
        }
        if context { return table.menu(for: event(.rightMouseDown)) }
        precondition(!flags.isEmpty)
        table.mouseDown(with: event(.leftMouseDown))
        return nil
    }

    static func handle(_ action: String, in app: Application, next: () -> Void) -> Bool {
        let ui = app.ui
        let table = ui.history.table
        let words = action.split(separator: " ", maxSplits: 1)
        let value = words.count == 2 ? String(words[1]) : ""
        switch words.first {
        case "multi":
            let selected = IndexSet(value.split(separator: ",").map { Int($0)! })
            precondition(selected.allSatisfy { (0..<table.numberOfRows).contains($0) })
            table.selectRowIndexes(selected, byExtendingSelection: false)
            table.scrollRowToVisible(table.selectedRow)
            next()
            return true
        case "review-fetch":
            precondition(ui.fetch.isEnabled)
            ui.fetch.performClick(nil)
            return true
        case "menu-fetch":
            let menu = NSApp.mainMenu!.items.compactMap(\.submenu).first { $0.title == "History" }!
            menu.update()
            let index = menu.indexOfItem(withTitle: "Review Fetch for Open Tabs…")
            precondition(index >= 0 && menu.items[index].isEnabled)
            menu.performActionForItem(at: index)
            return true
        default: break
        }
        guard testing else { return false }
        switch words.first {
        case "cmd-click", "shift-click":
            let modifiers: NSEvent.ModifierFlags = words[0] == "cmd-click" ? .command : .shift
            _ = click(Int(value)!, modifiers, in: table)
        case "down", "up", "shift-down", "shift-up":
            precondition(ui.window.makeFirstResponder(table))
            let modifiers: NSEvent.ModifierFlags = action.hasPrefix("shift") ?
                [.shift, .function, .numericPad] : [.function, .numericPad]
            table.keyDown(with: key(action.hasSuffix("down") ? 125 : 126, modifiers, in: ui.window))
        case "log-all":
            table.selectAll(nil)
        case "log-deselect":
            table.deselectAll(nil)
        case "log-move":
            let pair = value.split(separator: ",")
            let from = table.column(withIdentifier: NSUserInterfaceItemIdentifier(String(pair[0])))
            precondition(table.allowsColumnReordering && from >= 0)
            table.moveColumn(from, toColumn: Int(pair[1])!)
        case "cmd-copy":
            precondition(ui.window.makeFirstResponder(table))
            precondition(table.performKeyEquivalent(with: key(8, .command, in: ui.window)))
            focus = "table"
        case "copy-text":
            let view: NSView = value == "draft" ? ui.panel.message : ui.search
            precondition(ui.window.makeFirstResponder(view))
            let editor = ui.window.firstResponder as! NSTextView
            let range = NSRange(location: 0, length: (editor.string as NSString).length)
            precondition(range.length > 0 && editor.responds(to: #selector(NSText.copy(_:))))
            editor.setSelectedRange(range)
            let board = LogCopy.testBoard
            let count = board.changeCount
            precondition(!table.performKeyEquivalent(with: key(8, .command, in: ui.window)))
            precondition(board.changeCount == count)
            board.clearContents()
            precondition(editor.writeSelection(to: board, types: editor.writablePasteboardTypes))
            focus = value
        case "log-menu", "log-action", "log-button", "message-move", "message-replaced":
            let menu: NSMenu
            if words[0] == "log-button" {
                menu = ui.copyRows.menu!
                menu.delegate?.menuNeedsUpdate?(menu)
            } else {
                let index = words[0] == "log-menu" ? Int(value)! : table.selectedRow
                menu = click(index, [], in: table, context: true)!
            }
            items = [:]
            for item in menu.items {
                if let key = item.identifier?.rawValue { items[key] = item.isEnabled }
            }
            if words[0] != "log-menu" {
                let command = action.hasPrefix("message-") ? "message" : value
                let i = menu.items.firstIndex { $0.identifier?.rawValue == command }!
                precondition(menu.items[i].isEnabled)
                menu.performActionForItem(at: i)
                if words[0] == "message-move" {
                    table.selectRowIndexes([Int(value)!], byExtendingSelection: false)
                } else if words[0] == "message-replaced" {
                    LogCopy.testBoard.clearContents()
                    LogCopy.testBoard.setString("newer private copy", forType: .string)
                }
                if command == "message" || command == "details" { return true }
            }
        default: return false
        }
        next()
        return true
    }
}
