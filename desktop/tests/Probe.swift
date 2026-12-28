import AppKit

// Linked only into the test executable. Drive the real controls without sending
// system-wide events, displaying a window or reading pixels from the desktop.
@MainActor
enum Probe {
    private static let env = ProcessInfo.processInfo.environment
    private static let root = URL(fileURLWithPath: env["FIXTURE"]!)
    private static let output = URL(fileURLWithPath: env["EVIDENCE"]!)
    private static var started = Double(env["STARTED"]!)!
    // A single field edit can emit several changes before the run loop
    // returns. Consume just one capture for the action that requested it.
    private(set) static var sequence = 0
    private static var ready: Double?
    private static var response: Double?
    private static var edgeY: CGFloat = 0

    static func navigate(_ action: LogAction, in ui: HistoryWindow) {
        let menu = ui.paging.menu.menu!
        let index = action.rawValue + 1
        precondition(menu.item(at: index)?.isEnabled == true, "Unavailable log action: " + action.title)
        menu.performActionForItem(at: index)
    }

    static func workReady() {
        if ready == nil { ready = (Date().timeIntervalSince1970 - started) * 1000 }
    }

    private static var actions = env["ACTIONS"]!.components(separatedBy: "|")

    private static func arrow(_ table: NSTableView, down: Bool) {
        let key = String(UnicodeScalar(down ? NSDownArrowFunctionKey : NSUpArrowFunctionKey)!)
        let event = NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: [.function, .numericPad],
                                     timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: table.window!.windowNumber,
                                     context: nil, characters: key, charactersIgnoringModifiers: key,
                                     isARepeat: false, keyCode: down ? 125 : 126)!
        table.keyDown(with: event)
    }

    static func capture(_ welcome: TrialChooser) {
        let view = welcome.window.contentView!
        view.layoutSubtreeIfNeeded()
        precondition(welcome.example.isEnabled && welcome.workspace.isEnabled)
        precondition(welcome.example.keyEquivalent == "1" && welcome.workspace.keyEquivalent == "2")
        precondition(welcome.example.keyEquivalentModifierMask == .command &&
                     welcome.workspace.keyEquivalentModifierMask == .command)
        WorkNavigationProbe.checkWelcome(welcome)
        let bitmap = view.bitmapImageRepForCachingDisplay(in: view.bounds)!
        view.cacheDisplay(in: view.bounds, to: bitmap)
        try! bitmap.representation(using: .png, properties: [:])!.write(to: output.appendingPathComponent("welcome.png"))
    }

    static func step(_ app: Application) {
        guard !ManagerTimingProbe.holding else { return }
        if app.spacePicker?.checking == true && !ManagerTimingProbe.allowChecking { return }
        guard !app.ui.changes.pending, app.filesViewer?.pending != true, !app.readingMore, app.spacePicker?.loading != true else { return }
        if FamilyProbe.confirmSnapshot {
            FamilyProbe.confirmSnapshot = false
            if let review = app.spacePicker?.review {
                precondition(review.confirm.isEnabled)
                review.confirm.performClick(nil)
                return
            }
        }
        if app.checkpoints.pending || app.references.catalogPending || app.ui.history.cues.pending > 0 || (app.overview.panel?.cues.pending ?? 0) > 0 {
            let turn = sequence
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.01) {
                if turn == sequence { step(app) }
            }
            return
        }
        let ui = app.ui
        let table = ui.history.table
        let workWindow = app.work.sheet?.window ?? app.work.dashboard?.window
        let historyWindow = app.past.detail?.window ?? app.past.browser?.window
        let mainWindow = app.folderIssue?.window ?? app.tabPreview ?? app.links.sheet ?? app.commitSheet?.window ?? app.spacePicker?.window ?? ui.window
        let overviewWindow = app.overview.detail?.window ?? app.overview.panel?.window
        let fetch = app.overview.fetch
        let fetchWindow = fetch.auth?.window ?? fetch.detail?.window ?? fetch.sheet?.window
        let activityWindow = fetchWindow ?? overviewWindow ?? historyWindow ?? workWindow ?? mainWindow
        let window = app.filesViewer?.window ?? app.checkpoints.sheet?.window ?? app.references.picker?.window ?? app.cueSheet?.window ?? activityWindow
        let view = window.contentView!
        view.layoutSubtreeIfNeeded()
        let settled = (Date().timeIntervalSince1970 - started) * 1000
        sequence += 1
        let name = actions.removeFirst()
        let bitmap = view.bitmapImageRepForCachingDisplay(in: view.bounds)!
        view.cacheDisplay(in: view.bounds, to: bitmap)
        let original = table.selectedRow
        let displayedStatus = ui.status.stringValue
        func require(_ condition: Bool, _ detail: String) {
            guard !condition else { return }
            let reason = "\(name) row \(original): \(detail)\n"
            FileHandle.standardError.write(Data(reason.utf8))
            try! bitmap.representation(using: .png, properties: [:])!.write(to: output.appendingPathComponent("failure.png"))
            exit(1)
        }
        if !ui.changes.visible && app.spacePicker == nil && original >= 0 && table.numberOfSelectedRows == 1 {
            let column = table.column(withIdentifier: NSUserInterfaceItemIdentifier("Commit"))
            if column >= 0, !table.tableColumns[column].isHidden {
                let cell = table.view(atColumn: column, row: original, makeIfNecessary: true) as? NSTableCellView
                require(cell?.textField?.stringValue == String(ui.history.commits[original].sha.prefix(10)),
                    "selected row invisible or stale in \(table.visibleRect): \(cell?.textField?.stringValue ?? "none")")
            }
        }
        if !ui.changes.visible && app.spacePicker == nil && window === ui.window && table.numberOfSelectedRows == 1 &&
            original >= 0 && original + 1 < table.numberOfRows && !SelectionProbe.testing {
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
        let list = ui.panel.table
        let boxes = (0..<list.numberOfRows).compactMap { row -> NSButton? in
            let cell = list.view(atColumn: 0, row: row, makeIfNecessary: false) as? NSStackView
            return cell?.arrangedSubviews.first as? NSButton
        }
        let rowEncoder = JSONEncoder()
        rowEncoder.keyEncodingStrategy = .convertToSnakeCase
        var info: [String: Any] = [
            "windowOffset": ui.paging.window?.offset ?? 0,
            "windowTotal": ui.paging.window?.total ?? 0,
            "edgeScrollY": edgeY,
            "beforeAppendX": app.beforeAppend?.x ?? 0,
            "beforeAppendY": app.beforeAppend?.y ?? 0,
            "beforeAppendSHA": app.beforeAppend?.rowKey.id.sha ?? "",
            "draftFocused": ui.window.firstResponder === ui.panel.message,
            "visibleSHA": ui.history.captureViewport()?.rowKey.id.sha ?? "",
            "partialY": ui.history.captureViewport()?.y ?? 0,
            "partialX": ui.history.captureViewport()?.x ?? 0,
            "incomingLanes": ui.history.graphs.map(\.incoming),
            "navReadyMs": ready ?? settled,
            "navRespondMs": response ?? 0,
            "navSettledMs": settled,
            "profile": ui.profile.stringValue,
            "canOpenFolder": ui.open.isEnabled,
            "tabs": (0..<ui.tabs.segmentCount).map { ui.tabs.label(forSegment: $0) ?? "" },
            "checked": boxes.map { $0.state == .on },
            "enabled": boxes.map(\.isEnabled),
            "elapsed_ms": elapsed,
            "viewing": ui.viewing.stringValue,
            "target": ui.target.stringValue,
            "status": displayedStatus,
            "message": ui.panel.message.string,
            "editable": ui.panel.message.isEditable,
            "canUndo": ui.panel.message.undoManager?.canUndo == true,
            "files": ui.panel.draft?.files.map(\.path) ?? [],
            "working": ui.panel.draft?.workingPaths ?? [],
            "stageEnabled": ui.panel.stage.isEnabled,
            "commitEnabled": ui.panel.review.isEnabled,
            "tree": ui.panel.layout.selectedSegment == 1,
            "all": ui.panel.selectAll.state.rawValue,
            "visibleFiles": ui.panel.table.numberOfRows,
            "summary": ui.panel.summary.stringValue,
            "selection": ui.panel.selection.stringValue,
            "notice": ui.panel.notice.stringValue,
            "changes": try! JSONSerialization.jsonObject(with: JSONEncoder().encode(ui.panel.changes ?? [])),
            "combined": ui.combined.state == .on,
            "sources": ui.history.entries.map(\.label),
            "query": ui.search.stringValue,
            "selected": original,
            "sha": ui.sha.stringValue,
            "parents": ui.parents.stringValue,
            "rows": try! JSONSerialization.jsonObject(with: rowEncoder.encode(rows)),
            "graph": ui.history.graphs.map { row in
                ["node": row.node, "parents": row.parents, "links": row.continuing.map { [$0.from, $0.to] }] as [String: Any]
            },
        ]
        if let sheet = app.commitSheet {
            info["diff"] = sheet.diffText.string
            info["review"] = sheet.statusText.string
            info["confirm"] = sheet.confirm.isEnabled
            info["overwrite"] = sheet.acknowledgeOverwrite.isEnabled
            info["staging"] = sheet.tabs.isHidden
            info["acknowledge"] = sheet.acknowledge.isEnabled
        }
        OpenFolderProbe.record(app, into: &info)
        info["headCanReview"] = ui.panel.reviewHead.isEnabled && !ui.panel.reviewHead.isHidden
        info["headQuestion"] = app.headPrompt?.informativeText ?? ""
        info["saveWarning"] = ui.saveWarning.stringValue
        info["savePending"] = app.savePending
        info["canRetrySave"] = !ui.saveBar.isHidden && ui.retrySave.isEnabled
        info["saveExitPrompt"] = app.exitPrompt != nil
        ChangesProbe.record(ui, into: &info)
        WorkNavigationProbe.record(app, into: &info)
        SelectionProbe.record(app, into: &info)
        ManagerProbe.record(app, into: &info)
        DiscoveryBatchProbe.record(app, into: &info)
        FamilyProbe.record(app, into: &info)
        FetchProbe.record(app, into: &info)
        CheckpointProbe.record(app, into: &info)
        ReferenceProbe.record(app, into: &info)
        FilesProbe.record(app, into: &info)
        CueProbe.record(app, into: &info)
        OverviewProbe.record(app, into: &info)
        HistoryProbe.record(app, into: &info)
        WorkProbe.record(app, into: &info)
        LinkProbe.record(app, into: &info)
        try! JSONSerialization.data(withJSONObject: info).write(to: file.appendingPathExtension("json"))
        guard !actions.isEmpty else {
            if SelectionProbe.testing { LogCopy.testBoard.releaseGlobally() }
            NSApp.terminate(nil)
            return
        }
        let action = actions.removeFirst()
        ready = nil
        response = nil
        started = Date().timeIntervalSince1970
        let turn = sequence
        func next() {
            DispatchQueue.main.async {
                guard turn == sequence else { return }
                view.layoutSubtreeIfNeeded()
                step(app)
            }
        }
        if action.hasPrefix("save-wait ") || action == "head-after-drift" {
            let name = action == "head-after-drift" ? "continue" : String(action.dropFirst(10))
            precondition(!name.isEmpty && !name.contains("/") && name != "..")
            let gate = output.appendingPathComponent(name)
            let deadline = Date().addingTimeInterval(8)
            while !FileManager.default.fileExists(atPath: gate.path) && Date() < deadline {
                Thread.sleep(forTimeInterval: 0.02)
            }
            precondition(FileManager.default.fileExists(atPath: gate.path))
            if action == "head-after-drift" { app.resolveHead(accept: true) }
            else { next() }
            return
        }
        switch action {
        case "head-review": ui.panel.reviewHead.performClick(nil); return
        case "head-cancel": app.resolveHead(accept: false); return
        case "head-confirm": app.resolveHead(accept: true); return
        case "save-retry": ui.retrySave.performClick(nil); next(); return
        case "save-exit": precondition(!app.confirmExit()); next(); return
        case "save-stay": precondition(!app.resolveExit(.alertFirstButtonReturn)); next(); return
        default: break
        }
        if ManagerTimingProbe.handle(action, in: app, output: output, next: next) { return }
        if OpenFolderProbe.handle(action, app, root: root, next: next) { return }
        if ChangesProbe.handle(action, ui: ui, next: next) { return }
        if WorkNavigationProbe.handle(action, app, root: root, next: next) { return }
        if SelectionProbe.handle(action, in: app, next: next) { return }
        if DiscoveryBatchProbe.handle(action, in: app, root: root, next: next) { return }
        if FamilyProbe.handle(action, in: app, root: root, next: next) { return }
        if ManagerProbe.handle(action, in: app, root: root, next: next) { return }
        if FetchProbe.handle(action, in: app, next: next) { return }
        if CheckpointProbe.handle(action, in: app, output: output, next: next) { return }
        if action == "files-open" || action == "files-head" {
            let menu = ui.files.menu!
            let index = action == "files-open" ? 1 : 2
            require(ui.files.isEnabled && app.validateMenuItem(menu.item(at: index)!), "File view unavailable")
            menu.performActionForItem(at: index)
            return
        }
        if FilesProbe.handle(action, in: app, next: next) { return }
        if ReferenceProbe.handle(action, in: app, next: next) { return }
        if CueProbe.handle(action, in: app, next: next) { return }
        if OverviewProbe.handle(action, in: app, output: output, next: next) { return }
        if HistoryProbe.handle(action, in: app, next: next) { return }
        if WorkProbe.handle(action, in: app, next: next) { return }
        if LinkProbe.handle(action, in: app, next: next) { return }
        if action == "tree" || action == "flat" {
            ui.panel.layout.selectedSegment = action == "tree" ? 1 : 0
            ui.panel.layout.sendAction(ui.panel.layout.action!, to: ui.panel.layout.target)
            next()
        } else if action == "all-files" {
            require(ui.panel.selectAll.isEnabled, "bulk selection unavailable")
            ui.panel.selectAll.performClick(nil)
            next()
        } else if action.hasPrefix("folder ") || action.hasPrefix("fold ") {
            let path = String(action.dropFirst(action.hasPrefix("fold ") ? 5 : 7))
            let cell = (0..<list.numberOfRows).compactMap {
                list.view(atColumn: 0, row: $0, makeIfNecessary: true) as? NSStackView
            }.first { $0.toolTip == path }
            let position = action.hasPrefix("fold ") ? 1 : 0
            let button = cell?.arrangedSubviews[position] as? NSButton
            require(button?.isEnabled == true, "folder control missing")
            button?.performClick(nil)
            next()
        } else if action.hasPrefix("working ") || action.hasPrefix("indexed ") {
            let row = Int(action.dropFirst(8))!
            let cell = list.view(atColumn: 0, row: row, makeIfNecessary: true) as? NSStackView
            let menu = cell?.arrangedSubviews.last as? NSPopUpButton
            require(menu?.isEnabled == true, "version picker unavailable")
            menu?.selectItem(at: action.hasPrefix("working ") ? 1 : 0)
            if let menu { menu.sendAction(menu.action!, to: menu.target) }
            next()
        } else if action == "stage-review" {
            require(ui.panel.stage.isEnabled, "No working files to stage")
            ui.panel.stage.performClick(nil)
        } else if action == "staged" {
            require(ui.panel.useStaged.isEnabled, "Select Staged unavailable")
            ui.panel.useStaged.performClick(nil)
            next()
        } else if action == "review" {
            require(ui.panel.review.isEnabled, "Review unavailable")
            ui.panel.review.performClick(nil)
        } else if action == "add-folder", let picker = app.spacePicker {
            // The legacy synthetic profile can only add its own empty worktree.
            FamilyProbe.confirmSnapshot = true
            picker.addFolders([root.appendingPathComponent("empty").path])
        } else if let sheet = app.commitSheet {
            switch action {
            case "unstaged", "staged-diff":
                sheet.tabs.selectedSegment = action == "unstaged" ? 1 : 0
                sheet.tabs.sendAction(sheet.tabs.action!, to: sheet.tabs.target)
                next()
            case "ack":
                require(!sheet.confirm.isEnabled && sheet.acknowledge.isEnabled, "invalid confirmation gate")
                sheet.acknowledge.performClick(nil)
                next()
            case "replace":
                require(sheet.acknowledgeOverwrite.isEnabled && !sheet.confirm.isEnabled, "missing overwrite gate")
                sheet.acknowledgeOverwrite.performClick(nil)
                next()
            case "cancel":
                sheet.cancel.performClick(nil)
            case "commit", "stage-apply", "after-drift":
                if action != "after-drift" {
                    require(sheet.tabs.isHidden == (action == "stage-apply"), "wrong review kind")
                }
                guard sheet.confirm.isEnabled, let path = ui.panel.draft?.location.path,
                      URL(fileURLWithPath: path).deletingLastPathComponent().path == root.path,
                      FileManager.default.fileExists(atPath: root.appendingPathComponent("expected.json").path)
                else { fatalError("Expected a confirmed synthetic target") }
                if action == "after-drift" {
                    // The Python verifier changes the fixture after seeing the
                    // rendered preview, then explicitly releases this one input.
                    let flag = output.appendingPathComponent("continue")
                    let deadline = Date().addingTimeInterval(8)
                    while !FileManager.default.fileExists(atPath: flag.path) && Date() < deadline {
                        Thread.sleep(forTimeInterval: 0.02)
                    }
                    require(FileManager.default.fileExists(atPath: flag.path), "fixture change timed out")
                }
                sheet.confirm.performClick(nil)
            default: fatalError("Unexpected action in review sheet")
            }
        } else if action.hasPrefix("tab ") {
            let tab = Int(action.dropFirst(4))!
            require(!ui.tabs.isHidden && ui.tabs.bounds.width > 0 && ui.tabs.segmentCount > tab, "tab not present")
            ui.tabs.selectedSegment = tab
            ui.tabs.sendAction(ui.tabs.action!, to: ui.tabs.target)
            response = (Date().timeIntervalSince1970 - started) * 1000
        } else if action.hasPrefix("type ") {
            let editor = ui.panel.message
            require(editor.isEditable && ui.window.makeFirstResponder(editor), "editor disabled")
            editor.insertText(String(action.dropFirst(5)).replacingOccurrences(of: "\\n", with: "\n"),
                              replacementRange: editor.selectedRange())
            next()
        } else if action.hasPrefix("space ") {
            let index = Int(action.dropFirst(6))!
            list.selectRowIndexes(IndexSet(integer: index), byExtendingSelection: false)
            let key = NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: [],
                                       timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: ui.window.windowNumber,
                                       context: nil, characters: " ", charactersIgnoringModifiers: " ",
                                       isARepeat: false, keyCode: 49)!
            list.keyDown(with: key)
            next()
        } else if action.hasPrefix("pick ") {
            let index = Int(action.dropFirst(5))!
            let files = ui.panel.table
            let cell = files.view(atColumn: 0, row: index, makeIfNecessary: false) as? NSStackView
            let box = cell?.arrangedSubviews.first as? NSButton
            require(box?.isEnabled == true, "checkbox unavailable")
            box?.performClick(nil)
            next()
        } else if action == "pair" || action == "pin" || action == "target" {
            let control = action == "pair" ? ui.combined : (action == "pin" ? ui.pin : ui.panel.showLog)
            require(control.isEnabled, "control disabled for " + action)
            control.performClick(nil)
        } else if action.hasPrefix("find ") || action == "clear" {
            ui.search.stringValue = String(action.dropFirst(5))
            ui.search.sendAction(ui.search.action!, to: ui.search.target)
        } else if action.hasPrefix("files ") || action == "unfilter" {
            let filter = ui.panel.filter
            filter.stringValue = action == "unfilter" ? "" : String(action.dropFirst(6))
            filter.sendAction(filter.action!, to: filter.target)
            next()
        } else if action == "narrow" {
            ui.window.setContentSize(ui.window.contentMinSize)
            next()
        } else if action == "more" {
            navigate(.resume, in: ui)
        } else if action == "auto-edge" {
            let scroll = table.enclosingScrollView!
            table.scrollRowToVisible(table.numberOfRows - 1)
            scroll.layoutSubtreeIfNeeded()
            edgeY = table.visibleRect.minY
            let wheel = CGEvent(scrollWheelEvent2Source: nil, units: .pixel, wheelCount: 1,
                                wheel1: -6, wheel2: 0, wheel3: 0)!
            scroll.scrollWheel(with: NSEvent(cgEvent: wheel)!)
            require(app.readingMore, "No continuation on an explicit downward scroll")
        } else if action == "key-past-end" {
            ui.window.makeFirstResponder(table)
            arrow(table, down: true)
            require(app.readingMore, "Down should cross the page boundary")
        } else if action == "jump-focus" || action == "jump-select" {
            navigate(.oldest, in: ui)
            require(app.readingMore, "Expected an in-flight read")
            if action == "jump-select" {
                table.selectRowIndexes([4], byExtendingSelection: false)
            } else {
                require(ui.window.makeFirstResponder(ui.panel.message), "Draft unavailable during a read")
            }
        } else if action == "jump-down" || action == "jump-up" {
            let down = action == "jump-down"
            ui.window.makeFirstResponder(table)
            let key = String(UnicodeScalar(down ? NSDownArrowFunctionKey : NSUpArrowFunctionKey)!)
            let event = NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: [.command, .function],
                                         timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: ui.window.windowNumber,
                                         context: nil, characters: key, charactersIgnoringModifiers: key,
                                         isARepeat: false, keyCode: down ? 125 : 126)!
            require(table.performKeyEquivalent(with: event), "Log jump shortcut unavailable")
        } else if action == "partial-row" {
            let scroll = table.enclosingScrollView!
            let clip = scroll.contentView
            clip.scroll(to: NSPoint(x: 20, y: table.rect(ofRow: 80).minY + 13 - clip.contentInsets.top))
            scroll.reflectScrolledClipView(clip)
            require(!app.readingMore, "Layout started an automatic page")
            next()
        } else if action == "wheel-repeat" {
            let scroll = table.enclosingScrollView!
            let wheel = CGEvent(scrollWheelEvent2Source: nil, units: .pixel, wheelCount: 1,
                                wheel1: -1, wheel2: 0, wheel3: 0)!
            for _ in 0..<3 { scroll.scrollWheel(with: NSEvent(cgEvent: wheel)!) }
            require(app.readingMore, "Expected one page in flight")
            edgeY = table.visibleRect.minY
        } else if action == "jump-back" {
            navigate(.back, in: ui)
        } else if action == "jump-newer" {
            navigate(.newer, in: ui)
        } else if action == "jump-oldest" || action == "jump-newest" {
            navigate(action == "jump-oldest" ? .oldest : .newest, in: ui)
        } else if action == "jump-cancel" || action == "jump-switch" {
            navigate(.oldest, in: ui)
            require(app.readingMore, "Expected an in-flight read")
            if action == "jump-cancel" {
                navigate(.stop, in: ui)
            } else {
                ui.tabs.selectedSegment = 1
                NSApp.sendAction(ui.tabs.action!, to: ui.tabs.target, from: ui.tabs)
            }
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
