import AppKit

// Linked only into the test executable. Drive the real controls without sending
// system-wide events, displaying a window or reading pixels from the desktop.
@MainActor
enum Probe {
    private static let env = ProcessInfo.processInfo.environment
    private static let root = URL(fileURLWithPath: env["FIXTURE"]!)
    private static let output = URL(fileURLWithPath: env["EVIDENCE"]!)
    private static var started = Double(env["STARTED"]!)!
    private static var actions = env["ACTIONS"]!.components(separatedBy: "|")

    private static func arrow(_ table: NSTableView, down: Bool) {
        let key = String(UnicodeScalar(down ? NSDownArrowFunctionKey : NSUpArrowFunctionKey)!)
        let event = NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: [.function, .numericPad],
                                     timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: table.window!.windowNumber,
                                     context: nil, characters: key, charactersIgnoringModifiers: key,
                                     isARepeat: false, keyCode: down ? 125 : 126)!
        table.keyDown(with: event)
    }

    static func step(_ app: Application) {
        let ui = app.ui
        let table = ui.history.table
        let view = ui.window.contentView!
        let name = actions.removeFirst()
        let bitmap = view.bitmapImageRepForCachingDisplay(in: view.bounds)!
        view.cacheDisplay(in: view.bounds, to: bitmap)
        let original = table.selectedRow
        func require(_ condition: Bool, _ detail: String) {
            guard !condition else { return }
            let reason = "\(name) row \(original): \(detail)\n"
            FileHandle.standardError.write(Data(reason.utf8))
            try! bitmap.representation(using: .png, properties: [:])!.write(to: output.appendingPathComponent("failure.png"))
            exit(1)
        }
        if original >= 0 {
            let cell = table.view(atColumn: 1, row: original, makeIfNecessary: false) as? NSTableCellView
            require(cell?.textField?.stringValue == String(ui.history.commits[original].sha.prefix(10)),
                    "selected row invisible or stale in \(table.visibleRect): \(cell?.textField?.stringValue ?? "none")")
        }
        if original >= 0 && original + 1 < table.numberOfRows {
            arrow(table, down: true)
            require(table.selectedRow == original + 1, "Down did not advance")
            arrow(table, down: false)
            require(table.selectedRow == original, "Up did not return")
        }
        let elapsed = (Date().timeIntervalSince1970 - started) * 1000
        let file = output.appendingPathComponent(name)
        try! bitmap.representation(using: .png, properties: [:])!.write(to: file.appendingPathExtension("png"))

        let rows = ui.history.commits
        precondition(rows.count == table.numberOfRows)
        let info: [String: Any] = [
            "elapsed_ms": elapsed,
            "viewing": ui.viewing.stringValue,
            "target": ui.target.stringValue,
            "status": ui.status.stringValue,
            "selected": original,
            "sha": ui.sha.stringValue,
            "parents": ui.parents.stringValue,
            "rows": try! JSONSerialization.jsonObject(with: JSONEncoder().encode(rows)),
            "graph": ui.history.graphs.map { row in
                ["node": row.node, "parents": row.parents, "links": row.continuing.map { [$0.from, $0.to] }] as [String: Any]
            },
        ]
        try! JSONSerialization.data(withJSONObject: info).write(to: file.appendingPathExtension("json"))
        guard !actions.isEmpty else {
            NSApp.terminate(nil)
            return
        }
        let action = actions.removeFirst()
        started = Date().timeIntervalSince1970
        if action == "more" {
            precondition(ui.more.isEnabled)
            NSApp.sendAction(ui.more.action!, to: ui.more.target, from: ui.more)
        } else if action == "cross" {
            table.selectRowIndexes(IndexSet(integer: 99), byExtendingSelection: false)
            arrow(table, down: true)
            precondition(table.selectedRow == 100)
            table.scrollRowToVisible(100)
            view.layoutSubtreeIfNeeded()
            DispatchQueue.main.async { step(app) }
        } else if action.hasPrefix("open ") {
            app.openFolder(root.appendingPathComponent(String(action.dropFirst(5))).path)
        } else {
            let path = root.appendingPathComponent(action).path
            let menu = ui.switcher.menu!
            let index = menu.items.firstIndex { $0.toolTip == path }!
            menu.performActionForItem(at: index)
        }
    }
}
