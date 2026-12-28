import AppKit

@MainActor
enum ManagerProbe {
    private static var transitions = [[String: Any]]()

    private static func snapshot(_ app: Application) -> [String: Any] {
        let ui = app.ui
        let session = try! Session.load()
        let manager = session.manager!
        return [
            "active": ui.spaces.titleOfSelectedItem ?? "",
            "paths": app.openPaths, "selected": ui.tabs.selectedSegment,
            "labelPaths": (0..<ui.tabs.segmentCount).map { ui.tabs.toolTip(forSegment: $0)?.components(separatedBy: "\n").last ?? "" },
            "viewing": ui.viewing.toolTip?.components(separatedBy: "\n").first ?? "",
            "heading": ui.viewing.stringValue, "title": ui.window.title,
            "status": ui.status.stringValue, "sha": ui.sha.stringValue,
            "rows": ui.history.table.numberOfRows, "loading": app.readingMore,
            "target": ui.target.toolTip?.components(separatedBy: "\n").first ?? "",
            "message": ui.panel.message.string,
            "diskPaths": session.space ?? [], "diskViewing": manager.viewing ?? "",
            "diskName": manager.current?.name ?? "", "diskGroups": manager.spaces.map(\.paths),
            "diskTarget": session.target?.path ?? "", "diskDraft": session.drafts?.first?.message ?? "",
        ]
    }

    private static func geometry(_ picker: SpacePicker) -> [[String: Any]] {
        let list = picker.repositories
        return list.visible.indices.compactMap { i in
            guard let row = list.table.view(atColumn: 0, row: i, makeIfNecessary: false) else { return nil }
            var item: [String: Any] = ["path": list.visible[i].location.path, "width": row.bounds.width]
            for field in row.subviews where !field.isHidden {
                guard let id = field.identifier?.rawValue else { continue }
                item[id] = [field.frame.minX, field.frame.width, field.frame.minY, field.frame.height]
                if let label = field as? NSTextField { item[id + "Text"] = label.stringValue }
                if let help = field.toolTip { item[id + "Help"] = help }
            }
            return item
        }
    }

    static func record(_ app: Application, into info: inout [String: Any]) {
        let picker = app.spacePicker
        let state = picker?.state ?? app.managerState ?? RepoManagerState()
        let rows = picker?.repositories.visible ?? []
        // Record saved, open and still-pending combinations independently.
        // A correct preview alone cannot prove which space will be restored.
        info["mgrRoots"] = (state.scanRoots ?? []).map(\.path)
        info["mgrRegistered"] = state.entries.map { $0.location.path }
        info["plusOpen"] = app.tabChooser != nil
        info["plusRows"] = app.tabChooser?.rows.map { $0.location.path } ?? []
        info["plusCanOpen"] = app.tabChooser?.open.isEnabled == true
        info["plusStatus"] = app.tabChooser?.status.stringValue ?? ""
        info["mgrPrompt"] = picker?.review?.prompt ?? ""
        info["mgrAllowed"] = picker?.review?.confirm.isEnabled == true
        info["mgrSort"] = state.pathOrder == true ? "Path" : "Manual"
        info["mgrFavorites"] = state.favorites ?? []
        info["mgrWindow"] = [app.ui.window.contentView!.bounds.width, app.ui.window.contentView!.bounds.height]
        if let picker {
            info["mgrPaused"] = picker.hasPausedEdit
            info["mgrCanAdd"] = !picker.add.isHidden && picker.add.isEnabled
            info["mgrResumeVisible"] = !picker.resume.isHidden
            info["mgrCheckStatus"] = picker.checkStatus.stringValue
            info["mgrCompact"] = picker.repositories.compact
            info["mgrSource"] = String(describing: picker.repositories.browse)
            info["mgrInput"] = picker.name.stringValue
            info["mgrGeometry"] = geometry(picker)
            info["mgrFolderSummary"] = picker.feedback.summary.stringValue
            info["mgrFolderDetails"] = picker.feedback.report.string
            info["mgrRejected"] = picker.feedback.results.filter { $0.selected == nil && $0.searchRoot == nil }.map(\.path)
            info["mgrSearchable"] = picker.feedback.results.compactMap { $0.searchRoot?.path }
            info["mgrCanScan"] = !picker.feedback.scan.isHidden && !picker.feedback.view.isHidden
            info["mgrCanRescan"] = !picker.rescan.isHidden && picker.rescan.isEnabled
            if let panel = picker.discovery {
                let rows = panel.result?.rows ?? []
                info["scanMarkers"] = panel.result?.markers ?? 0
                info["scanBatch"] = panel.result?.lastBatch ?? 0
                info["scanRemaining"] = panel.result?.remaining ?? 0
                info["scanStale"] = panel.result?.stale ?? false
                info["scanCanContinue"] = panel.continueScan.isEnabled
                info["scanCanRestart"] = panel.restart.isEnabled
                info["scanReviewable"] = rows.filter(\.needsReview).map(\.path)
                info["scanReviewPrompt"] = panel.confirmation?.prompt ?? ""
                info["scanNew"] = rows.filter(\.selectable).map(\.path)
                info["scanChecked"] = panel.selected.map { rows[$0].path }
                info["scanRows"] = rows.map { ["path": $0.path, "status": $0.status, "detail": $0.detail] }
                info["scanRoots"] = panel.roots.map(\.path)
                info["scanSummary"] = panel.summary.stringValue
                info["scanNote"] = panel.note.stringValue
                info["scanDirs"] = panel.result?.directories ?? 0
                info["scanPartial"] = panel.result?.partial ?? ""
                info["scanSelectAll"] = panel.selectAll.state.rawValue
                info["scanCanRegister"] = panel.register.isEnabled
                info["scanCanRemember"] = panel.remember.isEnabled
            }
            info["mgrAccepted"] = picker.feedback.results.compactMap(\.selected)
            info["mgrEditor"] = picker.showsEditor
        }
        if !transitions.isEmpty {
            info["mgrImmediate"] = transitions
            info["mgrSettled"] = snapshot(app)
            transitions = []
        }
        info["mgrTabs"] = app.openPaths
        info["mgrTab"] = app.ui.tabs.selectedSegment
        info["mgrTarget"] = app.ui.target.toolTip?.components(separatedBy: "\n").first ?? ""
        info["mgrNames"] = state.spaces.map(\.name)
        info["mgrGroups"] = state.spaces.map(\.paths)
        info["mgrActive"] = state.current?.name ?? ""
        info["mgrOutside"] = app.ui.panel.targetHeading.stringValue.contains("OUTSIDE")
        info["mgrWarning"] = app.commitSheet?.targetHeading.stringValue ?? ""
        info["mgrSelected"] = picker?.paths ?? []
        info["mgrVisible"] = rows.map(\.location.path)
        info["mgrBranches"] = rows.map(\.location.branch)
        info["mgrFocus"] = picker?.repositories.selected?.location.path ?? ""
        info["mgrMissing"] = state.entries.filter { !$0.available }.map(\.location.path)
        info["mgrMain"] = state.entries.filter(\.main).map(\.location.path)
        info["mgrStatus"] = picker?.status.stringValue ?? ""
        info["mgrCanApply"] = picker?.apply.isEnabled ?? false
    }

    static func handle(_ action: String, in app: Application, root: URL, next: () -> Void) -> Bool {
        func click(_ button: NSButton) {
            precondition(button.isEnabled && !button.isHidden, "Inactive manager control: \(action)")
            button.performClick(nil)
        }
        func select(_ row: Int, in table: NSTableView) {
            precondition(table.isEnabled && (0..<table.numberOfRows).contains(row), "Unavailable row: \(action)")
            table.selectRowIndexes(IndexSet(integer: row), byExtendingSelection: false)
            table.scrollRowToVisible(row)
        }

        let words = action.split(separator: " ", maxSplits: 1)
        let value = words.count > 1 ? String(words[1]) : ""
        switch words.first {
        case "manager":
            let modes = app.ui.modes
            precondition(modes.isEnabled)
            modes.selectedSegment = 1
            modes.sendAction(modes.action!, to: modes.target)
            return true
        case "burst":
            // Read before control returns to the main run loop. No Git
            // completion can erase an incorrect intermediate selection.
            for word in value.split(separator: ",") {
                let menu = app.ui.spaces
                precondition(menu.isEnabled)
                menu.selectItem(at: Int(word)! + 1)
                menu.sendAction(menu.action!, to: menu.target)
                transitions.append(snapshot(app))
                if value == "0" || value == "1" {
                    let view = app.ui.window.contentView!
                    view.layoutSubtreeIfNeeded()
                    let bitmap = view.bitmapImageRepForCachingDisplay(in: view.bounds)!
                    view.cacheDisplay(in: view.bounds, to: bitmap)
                    let evidence = URL(fileURLWithPath: ProcessInfo.processInfo.environment["EVIDENCE"]!)
                    let url = evidence.appendingPathComponent("switch-now-" + value + ".png")
                    try! bitmap.representation(using: .png, properties: [:])!.write(to: url)
                }
            }
            return true
        case "manager-reload":
            let menu = NSApp.mainMenu!.items.compactMap(\.submenu).first { $0.title == "History" }!
            menu.performActionForItem(at: menu.indexOfItem(withTitle: "Reload"))
            return true
        case "tab-plus": click(app.ui.addTab); return true
        case "plus-find", "plus-pick", "plus-open", "plus-enter", "plus-manager", "plus-close":
            let picker = app.tabChooser!
            switch words.first {
            case "plus-find":
                picker.search.stringValue = value
                picker.search.sendAction(picker.search.action!, to: picker.search.target)
            case "plus-pick": select(Int(value)!, in: picker.table)
            case "plus-close": click(picker.cancel); return true
            case "plus-manager": click(picker.manager); return true
            case "plus-open": click(picker.open); return true
            default:
                let event = NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: [],
                    timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: picker.table.window!.windowNumber,
                    context: nil, characters: "\r", charactersIgnoringModifiers: "\r", isARepeat: false, keyCode: 36)!
                picker.table.keyDown(with: event)
                return true
            }
            next()
            return true
        case "drag-tab", "drag-tab-cancel":
            let pair = value.split(separator: ",").map { Int($0)! }
            let tabs = app.ui.tabs
            func event(_ kind: NSEvent.EventType, _ i: Int) -> NSEvent {
                let point = tabs.convert(NSPoint(x: CGFloat(i) * 126 + 63, y: 13), to: nil)
                return NSEvent.mouseEvent(with: kind, location: point, modifierFlags: [],
                    timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: tabs.window!.windowNumber,
                    context: nil, eventNumber: 0, clickCount: 1, pressure: 1)!
            }
            tabs.mouseDown(with: event(.leftMouseDown, pair[0]))
            tabs.mouseDragged(with: event(.leftMouseDragged, pair[1]))
            precondition(tabs.dropIndex == pair[1], "No reorder feedback")
            if words.first == "drag-tab-cancel" { tabs.cancelOperation(nil) }
            tabs.mouseUp(with: event(.leftMouseUp, pair[1]))
            next()
            return true
        case "close-tab": click(app.ui.closeTab); return true
        case "quick":
            let menu = app.ui.spaces
            let index = Int(value)! + 1
            precondition(menu.isEnabled && (1..<menu.numberOfItems).contains(index), "Unavailable space: \(action)")
            menu.selectItem(at: index)
            menu.sendAction(menu.action!, to: menu.target)
            return true
        default: break
        }

        guard action.hasPrefix("m-"), let picker = app.spacePicker else { return false }
        let list = picker.repositories
        switch words.first {
        case "m-size":
            let size = value.split(separator: "x").map { Int($0)! }
            picker.window.setContentSize(NSSize(width: size[0], height: size[1]))
            picker.window.contentView?.layoutSubtreeIfNeeded()
        case "m-source":
            let source = picker.source
            precondition(source.isEnabled && !source.isHidden)
            source.selectItem(at: ["all", "favorites", "recent", "tabs"].firstIndex(of: value)!)
            source.sendAction(source.action!, to: source.target)
        case "m-resume": click(picker.resume)
        case "m-create-only": click(picker.createOnly); return true
        case "m-name-enter":
            picker.name.sendAction(picker.name.action!, to: picker.name.target)
            if app.spacePicker == nil { return true }
        case "m-browse":
            let buttons = ["all": picker.all, "favorites": picker.favorites, "recent": picker.recent, "tabs": picker.tabs]
            click(buttons[value]!)
        case "m-work":
            picker.modes.selectedSegment = 0
            picker.modes.sendAction(picker.modes.action!, to: picker.modes.target)
            if app.spacePicker == nil { return true }
        case "m-details": click(picker.feedback.details)
        case "m-dismiss": click(picker.feedback.dismiss)
        case "m-sort-path", "m-sort-manual":
            picker.order.selectedSegment = words.first == "m-sort-path" ? 1 : 0
            picker.order.sendAction(picker.order.action!, to: picker.order.target)
        case "m-select":
            let paths = value.split(separator: ";").map { root.path + "/" + $0 }
            let indexes = IndexSet(list.visible.indices.filter { paths.containsPath(list.visible[$0].location.path) })
            precondition(indexes.count == paths.count, "A requested row is unavailable")
            list.table.selectRowIndexes(indexes, byExtendingSelection: false)
        case "m-drag-family", "m-drag-member", "m-drag-space":
            let pair = value.split(separator: ",").map { Int($0)! }
            let table = words.first == "m-drag-family" ? list.table :
                (words.first == "m-drag-member" ? picker.members : picker.spaces)
            TableDrag(table).move(from: pair[0], to: pair[1])
        case "m-forget": click(picker.forget)
        case "m-delete": click(picker.deleteSpace)
        case "m-confirm": click(picker.review!.confirm)
        case "m-keep": click(picker.review!.keep)
        case "m-scan-restart": click(picker.discovery!.restart); return true
        case "m-scan-continue", "m-scan-continue-stop", "m-scan-continue-drift":
            if words.first == "m-scan-continue-drift" {
                let gate = URL(fileURLWithPath: ProcessInfo.processInfo.environment["EVIDENCE"]!)
                    .appendingPathComponent("continue").path
                let deadline = Date().addingTimeInterval(25)
                while !FileManager.default.fileExists(atPath: gate) && Date() < deadline {
                    Thread.sleep(forTimeInterval: 0.01)
                }
                precondition(FileManager.default.fileExists(atPath: gate))
            }
            click(picker.discovery!.continueScan)
            if words.first == "m-scan-continue-stop" {
                let stop = picker.discovery!.stop
                stop.sendAction(stop.action!, to: stop.target)
            }
            return true
        case "m-scan", "m-scan-stop":
            click(picker.feedback.scan)
            if words.first == "m-scan-stop" {
                let stop = picker.discovery!.stop
                stop.sendAction(stop.action!, to: stop.target)
            }
            return true
        case "m-rescan":
            picker.roots.selectItem(at: Int(value) ?? 0)
            click(picker.rescan)
            return true
        case "m-save-root": click(picker.discovery!.remember); return true
        case "m-scan-back": click(picker.discovery!.back); return true
        case "m-scan-all": click(picker.discovery!.selectAll)
        case "m-scan-review":
            let panel = picker.discovery!
            let path = root.path + "/" + value
            let row = panel.result!.rows.firstIndex { $0.path.utf8.elementsEqual(path.utf8) }!
            select(row, in: panel.table)
            click(panel.review)
        case "m-scan-verify":
            click(picker.discovery!.confirmation!.confirm)
            return true
        case "m-scan-cancel-review":
            click(picker.discovery!.confirmation!.keep)
        case "m-scan-pick":
            let panel = picker.discovery!
            let path = root.path + "/" + value
            let row = panel.result!.rows.firstIndex { $0.path.utf8.elementsEqual(path.utf8) }!
            let box = panel.table.view(atColumn: 0, row: row, makeIfNecessary: true) as! NSButton
            click(box)
        case "m-register", "m-register-drift":
            if words.first == "m-register-drift" {
                let output = URL(fileURLWithPath: ProcessInfo.processInfo.environment["EVIDENCE"]!)
                let gate = output.appendingPathComponent("continue").path
                let deadline = Date().addingTimeInterval(15)
                while !FileManager.default.fileExists(atPath: gate) && Date() < deadline {
                    Thread.sleep(forTimeInterval: 0.01)
                }
                precondition(FileManager.default.fileExists(atPath: gate))
            }
            click(picker.discovery!.register)
            return true
        case "m-add", "m-preview-add":
            FamilyProbe.confirmSnapshot = words.first == "m-add"
            precondition(picker.add.isEnabled && !picker.add.isHidden, "Add Folders is unavailable")
            // Inject only the file dialog result. Discovery and identity checks
            // still run asynchronously in the same handler as the visible app.
            picker.addFolders(value.split(separator: ";").map { root.appendingPathComponent(String($0)).path })
            return true
        case "m-find", "m-clear":
            list.search.stringValue = value
            list.search.sendAction(list.search.action!, to: list.search.target)
        case "m-open", "m-check", "m-fold", "m-star", "m-row-open":
            // Git records the fixture's exact spelling. A file URL on
            // macOS may decompose Korean text before the row lookup.
            let path = root.path + "/" + value
            guard let row = list.visible.firstIndex(where: { $0.location.path.utf8.elementsEqual(path.utf8) }) else {
                fatalError("Worktree not visible: \(action)")
            }
            select(row, in: list.table)
            if words.first == "m-open" {
                list.table.sendAction(list.table.doubleAction!, to: list.table.target)
                if app.spacePicker == nil { return true }
            } else {
                let cell = list.table.view(atColumn: 0, row: row, makeIfNecessary: true)!
                let ids = ["m-fold": "repoDisclosure", "m-star": "repoStar", "m-check": "repoCheck",
                           "m-row-open": "repoOpen"]
                let id = ids[String(words[0])]!
                let button = cell.subviews.first { $0.identifier?.rawValue == id } as! NSButton
                click(button)
                if app.spacePicker == nil { return true }
            }
        case "m-row":
            if !picker.showsEditor { click(picker.tabs) }
            select(Int(value)!, in: picker.members)
        case "m-space": select(Int(value)!, in: picker.spaces)
        case "m-up": click(picker.up)
        case "m-down": click(picker.down)
        case "m-close": click(picker.remove)
        case "m-earlier": click(picker.spaceUp)
        case "m-later": click(picker.spaceDown)
        case "m-plus": click(picker.plus)
        case "m-as": click(picker.saveAs)
        case "m-update": click(picker.replace)
        case "m-name", "m-rename":
            precondition(!picker.name.isHidden, "No space being named")
            picker.name.stringValue = value
            picker.controlTextDidChange(Notification(name: NSText.didChangeNotification, object: picker.name))
        case "m-apply": click(picker.apply); return true
        case "m-cancel":
            precondition(picker.cancel.title == "Cancel")
            click(picker.cancel)
        case "m-done":
            precondition(picker.cancel.title == "Done")
            click(picker.cancel)
            return true
        case "m-tabs": click(picker.tabs)
        default: fatalError("Unexpected manager action: \(action)")
        }
        next()
        return true
    }
}

// The probe exercises the table's own writer, validation and drop callbacks.
// No system drag or general pasteboard is needed to test an in-app move.
@MainActor
private final class TableDrag: NSObject, NSDraggingInfo {
    let table: NSTableView
    init(_ table: NSTableView) { self.table = table }

    func move(from: Int, to: Int) {
        let data = table.dataSource!
        let row = from < to ? to + 1 : to
        precondition(data.tableView?(table, pasteboardWriterForRow: from) != nil)
        precondition(data.tableView?(table, validateDrop: self, proposedRow: row,
                                      proposedDropOperation: .above) == .move)
        precondition(data.tableView?(table, acceptDrop: self, row: row, dropOperation: .above) == true)
    }

    var draggingSource: Any? { table }
    var draggingDestinationWindow: NSWindow? { table.window }
    var draggingSourceOperationMask: NSDragOperation { .move }
    var draggingLocation: NSPoint { .zero }
    var draggedImageLocation: NSPoint { .zero }
    nonisolated var draggedImage: NSImage? { nil }
    var draggingPasteboard: NSPasteboard { fatalError("Unexpected pasteboard access") }
    var draggingSequenceNumber: Int { 1 }
    var draggingFormation: NSDraggingFormation = .none
    var animatesToDestination = false
    var numberOfValidItemsForDrop = 1
    var springLoadingHighlight: NSSpringLoadingHighlight { .none }
    func resetSpringLoading() {}
    func slideDraggedImage(to screenPoint: NSPoint) {}
    nonisolated override func namesOfPromisedFilesDropped(atDestination dropDestination: URL) -> [String]? { nil }
    func enumerateDraggingItems(options: NSDraggingItemEnumerationOptions, for view: NSView?,
                                classes: [AnyClass], searchOptions: [NSPasteboard.ReadingOptionKey: Any] = [:],
                                using block: (NSDraggingItem, Int, UnsafeMutablePointer<ObjCBool>) -> Void) {}
}
