import AppKit

@MainActor
enum ManagerProbe {
    static func record(_ app: Application, into info: inout [String: Any]) {
        let picker = app.spacePicker
        let state = picker?.state ?? app.managerState ?? RepoManagerState()
        let rows = picker?.repositories.visible ?? []
        // Record saved, open and still-pending combinations independently.
        // A correct preview alone cannot prove which space will be restored.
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
        case "manager": click(app.ui.space); return true
        case "manager-reload":
            let menu = NSApp.mainMenu!.items.compactMap(\.submenu).first { $0.title == "History" }!
            menu.performActionForItem(at: menu.indexOfItem(withTitle: "Reload"))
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
        case "m-add":
            precondition(picker.add.isEnabled && !picker.add.isHidden, "Add Folders is unavailable")
            // Inject only the file dialog result. Discovery and identity checks
            // still run asynchronously in the same handler as the visible app.
            picker.addFolders(value.split(separator: ";").map { root.appendingPathComponent(String($0)).path })
            return true
        case "m-find", "m-clear":
            list.search.stringValue = value
            list.search.sendAction(list.search.action!, to: list.search.target)
        case "m-open", "m-check", "m-fold":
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
                let cell = list.table.view(atColumn: 0, row: row, makeIfNecessary: true) as! NSStackView
                let index = words.first == "m-fold" ? 1 : 0
                guard let button = cell.arrangedSubviews[index] as? NSButton else {
                    fatalError("Worktree control not visible: \(action)")
                }
                click(button)
            }
        case "m-row": select(Int(value)!, in: picker.members)
        case "m-space": select(Int(value)!, in: picker.spaces)
        case "m-up": click(picker.up)
        case "m-down": click(picker.down)
        case "m-close": click(picker.remove)
        case "m-earlier": click(picker.spaceUp)
        case "m-later": click(picker.spaceDown)
        case "m-plus": click(picker.plus)
        case "m-as": click(picker.saveAs)
        case "m-update": click(picker.replace)
        case "m-name":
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
