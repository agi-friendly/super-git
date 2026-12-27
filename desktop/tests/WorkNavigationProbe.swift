import AppKit

// Keep all input within the offscreen controls. No event is posted to the
// system, and row copying uses only the separate selection test board.
@MainActor
enum WorkNavigationProbe {
    private final class WheelEvent: NSEvent {
        var position = NSPoint.zero
        override var buttonNumber: Int { 2 }
        override var clickCount: Int { 1 }
        override var locationInWindow: NSPoint { position }
    }

    private static var accepted = false

    static func record(_ app: Application, into info: inout [String: Any]) {
        guard SelectionProbe.testing else { return }
        let ui = app.ui
        info["numberAccepted"] = accepted
        let destinations = ui.switcher.itemArray.dropFirst()
        info["numbersDestinations"] = destinations.map { $0.toolTip ?? "" }
        info["numbersMenu"] = destinations.map(\.keyEquivalent)
        let history = NSApp.mainMenu!.items.compactMap(\.submenu).first { $0.title == "History" }!
        precondition(!history.items.contains { $0.keyEquivalent.count == 1 && Int($0.keyEquivalent) != nil })
        let manager = app.spacePicker?.state ?? app.managerState
        let editor = app.aliasEditor ?? app.spacePicker?.aliasEditor
        info["navAliasOpen"] = editor != nil
        info["navAliasText"] = editor?.input.stringValue ?? ""
        info["navCanSave"] = editor?.saveButton.isEnabled == true
        info["navAliases"] = app.openPaths.map { path in
            app.tabLocation(path).flatMap { manager?.alias(for: $0) } ?? ""
        }
        info["navAliasNames"] = manager?.aliases?.map(\.name) ?? []
        info["navReopen"] = ui.tabs.canReopen
        info["navTabTips"] = app.openPaths.indices.map { ui.tabs.toolTip(forSegment: $0) ?? "" }
        info["navNames"] = ui.history.entries.map(\.names)
        info["navHead"] = app.checkout?.head ?? ""
        info["navSubjects"] = ui.history.entries.indices.map { ui.history.text(for: "Subject", row: $0) }
        info["navRefMenu"] = ui.refNames.itemArray.dropFirst().map(\.title)
        let columns = ui.history.table.tableColumns
        info["navColumnWidths"] = Dictionary(uniqueKeysWithValues: columns.map { ($0.identifier.rawValue, $0.width) })
        info["navColumnOrder"] = columns.map { $0.identifier.rawValue }
        info["navHidden"] = columns.filter(\.isHidden).map { $0.identifier.rawValue }
    }

    private static func choose(_ menu: NSMenu, title: String) {
        let index = menu.indexOfItem(withTitle: title)
        precondition(index >= 0 && menu.items[index].isEnabled, "Unavailable command: \(title)")
        menu.performActionForItem(at: index)
    }

    private static func tabEvent(_ action: String, index: Int, tabs: WorkTabs) {
        let box = tabs.closeRect(for: index)
        tabs.scrollToVisible(box)
        let x = action == "nav-close" ? box.midX : box.minX + 55
        let point = tabs.convert(NSPoint(x: x, y: box.midY), to: nil)
        func event(_ type: NSEvent.EventType) -> NSEvent {
            NSEvent.mouseEvent(with: type, location: point, modifierFlags: [],
                timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: tabs.window!.windowNumber,
                context: nil, eventNumber: 0, clickCount: 1, pressure: 1)!
        }
        switch action {
        case "nav-close":
            tabs.mouseDown(with: event(.leftMouseDown))
            tabs.mouseUp(with: event(.leftMouseUp))
        case "nav-middle":
            let wheel = WheelEvent()
            wheel.position = point
            tabs.otherMouseDown(with: wheel)
            tabs.otherMouseUp(with: wheel)
        default:
            let menu = tabs.menu(for: event(.rightMouseDown))!
            let title = ["nav-context-reopen": "Reopen Closed Tab", "nav-context-close": "Close Tab",
                         "nav-context-alias": "Set Repository Alias…"][action]!
            choose(menu, title: title)
        }
    }

    private static func tabKey(_ flags: NSEvent.ModifierFlags, in window: NSWindow) -> NSEvent {
        let text = flags.contains(.shift) ? "\u{19}" : "\t"
        return NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: flags,
            timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
            context: nil, characters: text, charactersIgnoringModifiers: "\t", isARepeat: false, keyCode: 48)!
    }

    private static func numberKey(_ key: String, in window: NSWindow,
                                  flags: NSEvent.ModifierFlags = .command) -> NSEvent {
        let codes: [UInt16] = [29, 18, 19, 20, 21, 23, 22, 26, 28, 25]
        return NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: flags,
            timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
            context: nil, characters: key, charactersIgnoringModifiers: key, isARepeat: false, keyCode: codes[Int(key)!])!
    }

    // Dispatch the actual chooser equivalents without leaving the welcome
    // screen or preparing example repositories for this routing check.
    private final class Choice: NSObject {
        var button: NSButton?
        @objc func receive(_ sender: NSButton) { button = sender }
    }

    static func checkWelcome(_ welcome: TrialChooser) {
        for button in [welcome.example, welcome.workspace] {
            let sink = Choice()
            let target = button.target
            let action = button.action
            button.target = sink
            button.action = #selector(Choice.receive(_:))
            precondition(welcome.window.performKeyEquivalent(with: numberKey(button.keyEquivalent, in: welcome.window)))
            precondition(sink.button === button)
            button.target = target
            button.action = action
        }
    }

    private static func checkTabFocus(_ ui: HistoryWindow) {
        precondition(!ui.tabs.performKeyEquivalent(with: numberKey("1", in: ui.window)))
        precondition(!ui.tabs.performKeyEquivalent(with: numberKey("2", in: ui.window)))
        precondition(!ui.tabs.performKeyEquivalent(with: tabKey(.control, in: ui.window)))
        precondition(!ui.tabs.performKeyEquivalent(with: tabKey([.control, .shift], in: ui.window)))
    }

    static func handle(_ action: String, _ app: Application, root: URL, next: () -> Void) -> Bool {
        let words = action.split(separator: " ", maxSplits: 1)
        let code = String(words[0])
        guard code == "number" || code == "numbers" || code.hasPrefix("nav-") || code == "m-alias" || code.hasPrefix("m-context-") else { return false }
        let value = words.count == 2 ? String(words[1]) : ""
        let ui = app.ui
        let editor = app.aliasEditor ?? app.spacePicker?.aliasEditor
        switch code {
        case "number", "numbers":
            precondition(ui.window.makeFirstResponder(ui.history.table))
            let paths = app.openPaths
            for flags: NSEvent.ModifierFlags in [[], .control, [.command, .shift], [.command, .option]] {
                precondition(!ui.tabs.performKeyEquivalent(with: numberKey("1", in: ui.window, flags: flags)))
            }
            for item in value.split(separator: ",") {
                let key = numberKey(String(item), in: ui.window)
                accepted = ui.window.performKeyEquivalent(with: key)
                precondition(app.openPaths.samePaths(paths))
            }
            if app.readingMore { return true }
        case "nav-ctrl-tab", "nav-ctrl-backtab":
            precondition(ui.window.makeFirstResponder(ui.history.table))
            for flags: NSEvent.ModifierFlags in [[], .shift, [.control, .option], [.command, .control]] {
                precondition(!ui.tabs.performKeyEquivalent(with: tabKey(flags, in: ui.window)))
            }
            let flags: NSEvent.ModifierFlags = code == "nav-ctrl-tab" ? .control : [.control, .shift]
            precondition(ui.window.performKeyEquivalent(with: tabKey(flags, in: ui.window)))
            return true
        case "nav-check-tab-focus":
            checkTabFocus(ui)
        case "nav-close", "nav-middle", "nav-context-close", "nav-context-reopen", "nav-context-alias":
            tabEvent(code, index: Int(value)!, tabs: ui.tabs)
            if code != "nav-context-alias" { return true }
        case "nav-cmd-w", "nav-cmd-t", "nav-reopen", "nav-next", "nav-previous":
            let menu = NSApp.mainMenu!.items.compactMap(\.submenu).first { $0.title == "File" }!
            menu.update()
            let key = ["nav-cmd-w": "w", "nav-cmd-t": "t", "nav-reopen": "T",
                       "nav-next": "}", "nav-previous": "{"][code]!
            let item = menu.items.first { $0.keyEquivalent == key }!
            precondition(item.isEnabled && item.keyEquivalentModifierMask.contains(.command))
            choose(menu, title: item.title)
            return true
        case "m-alias", "m-context-forget", "m-context-open":
            let picker = app.spacePicker!
            let path = root.path + "/" + value
            let i = picker.repositories.visible.firstIndex { $0.location.path.utf8.elementsEqual(path.utf8) }!
            let menu = picker.repositoryMenu(forRow: i)!
            let id = code == "m-alias" ? "setAlias" : (code == "m-context-forget" ? "forget" : "openLog")
            let item = menu.items.first { $0.identifier?.rawValue == id }!
            choose(menu, title: item.title)
            if code == "m-context-open" { return true }
        case "nav-alias":
            let editor = editor!
            editor.input.stringValue = value
            editor.controlTextDidChange(Notification(name: NSControl.textDidChangeNotification, object: editor.input))
        case "nav-save", "nav-clear", "nav-cancel":
            let work = app.aliasEditor != nil
            let button = code == "nav-save" ? editor!.saveButton : (code == "nav-clear" ? editor!.clear : editor!.cancel)
            precondition(button.isEnabled)
            button.performClick(nil)
            if work && code != "nav-clear" { return true }
        case "nav-input":
            let field: NSView
            switch value {
            case "draft": field = ui.panel.message
            case "search": field = ui.search
            case "manager": field = app.spacePicker!.repositories.search
            default: fatalError("Unknown text field")
            }
            precondition(ui.window.makeFirstResponder(field))
            let text = ui.window.firstResponder as! NSTextView
            checkTabFocus(ui)
            let before = text.string
            let original = app.openPaths
            let count = app.managerState?.entries.count
            let menu = NSApp.mainMenu!.items.compactMap(\.submenu).first { $0.title == "File" }!
            text.setSelectedRange(NSRange(location: (before as NSString).length, length: 0))
            text.insertText(" ", replacementRange: text.selectedRange())
            text.deleteBackward(nil)
            text.setMarkedText("한", selectedRange: NSRange(location: 1, length: 0),
                               replacementRange: text.selectedRange())
            precondition(text.hasMarkedText())
            checkTabFocus(ui)
            for title in ["Close Tab", "Open Tab…", "Repo Manager…", "Reopen Closed Tab"] {
                precondition(!app.validateMenuItem(menu.item(withTitle: title)!))
            }
            text.insertText("", replacementRange: text.markedRange())
            text.unmarkText()
            precondition(ui.window.firstResponder === text && text.string == before)
            precondition(original.samePaths(app.openPaths) && app.managerState?.entries.count == count)
            precondition(app.spacePicker?.review == nil && app.commitSheet == nil)
        case "nav-editor-keys":
            let field = editor!.input
            precondition(ui.window.makeFirstResponder(field))
            let text = field.currentEditor() as! NSTextView
            let original = field.stringValue
            text.setSelectedRange(NSRange(location: (original as NSString).length, length: 0))
            text.insertText(" ", replacementRange: text.selectedRange())
            text.deleteBackward(nil)
            text.setMarkedText("한", selectedRange: NSRange(location: 1, length: 0),
                               replacementRange: text.selectedRange())
            precondition(text.hasMarkedText())
            checkTabFocus(ui)
            editor!.cancel.performClick(nil)
            precondition(app.aliasEditor != nil || app.spacePicker?.aliasEditor != nil)
            text.insertText("", replacementRange: text.markedRange())
            text.unmarkText()
            precondition(field.stringValue == original)
        case "nav-refs":
            precondition(ui.refNames.window === ui.window && !ui.refNames.isHiddenOrHasHiddenAncestor &&
                         ui.refNames.bounds.width > 40 && ui.refNames.visibleRect.width > 40 &&
                         ui.refNames.isEnabled && ui.refNames.numberOfItems > 1)
            ui.refNames.menu?.update()
        case "nav-view":
            choose(ui.refNames.menu!, title: value)
            return true
        case "nav-column", "nav-reset":
            let menu = ui.history.columnsButton.menu!
            menu.delegate?.menuNeedsUpdate?(menu)
            let id = code == "nav-reset" ? "RestoreColumns" : value
            let i = menu.items.firstIndex { $0.identifier?.rawValue == id }!
            precondition(menu.items[i].isEnabled, "Disabled column: \(id)")
            menu.performActionForItem(at: i)
        case "nav-width":
            let parts = value.split(separator: ",")
            let column = ui.history.table.tableColumns.first { $0.identifier.rawValue == parts[0] }!
            column.width = CGFloat(Int(parts[1])!)
        default: fatalError("Unknown navigation action \(action)")
        }
        next()
        return true
    }
}
