import AppKit

@MainActor
enum LinkProbe {
    static func record(_ app: Application, into info: inout [String: Any]) {
        let ui = app.ui
        info["linkSummary"] = ui.linkSummary.stringValue
        info["marked"] = !ui.unmark.isHidden
        info["jump"] = !ui.jump.isHidden && ui.jump.isEnabled
        info["back"] = !ui.back.isHidden && ui.back.isEnabled
        info["linkTitle"] = ui.linkedWork.title
        info["badges"] = ui.history.entries.indices.filter { ui.history.linked.contains(ui.history.entries[$0].id) }
        if let form = app.links.naming {
            info["naming"] = form.status.stringValue
        }
        if let panel = app.links.browser {
            info["group"] = panel.name.stringValue
            info["members"] = panel.rows.map(\.sha)
            info["selectedMember"] = panel.sha.stringValue
            info["openMember"] = panel.open.isEnabled
            info["addMember"] = panel.add.isEnabled
            info["addTitle"] = panel.add.title
            info["linkStatus"] = panel.status.stringValue
            info["memberStates"] = panel.rows.indices.compactMap { i in
                let row = panel.table.view(atColumn: 0, row: i, makeIfNecessary: true) as? NSStackView
                return (row?.arrangedSubviews.last as? NSTextField)?.stringValue
            }
        }
    }

    static func handle(_ action: String, in app: Application, next: () -> Void) -> Bool {
        func click(_ button: NSButton) {
            precondition(button.isEnabled && !button.isHidden, "Inactive link control for \(action)")
            button.performClick(nil)
        }
        if let sheet = app.links.naming {
            if action == "cancel-link" {
                click(sheet.cancel)
            } else {
                precondition(action.hasPrefix("name "))
                sheet.name.stringValue = String(action.dropFirst(5))
                click(sheet.save)
            }
            return true
        }
        if let panel = app.links.browser {
            if action.hasPrefix("member ") {
                let index = Int(action.dropFirst(7))!
                panel.table.selectRowIndexes(IndexSet(integer: index), byExtendingSelection: false)
                next()
            } else if action.hasPrefix("rename ") {
                panel.name.stringValue = String(action.dropFirst(7))
                panel.controlTextDidChange(Notification(name: NSText.didChangeNotification, object: panel.name))
                click(panel.rename)
            } else if action.hasPrefix("group-search ") {
                let old = panel.groupID
                panel.search.stringValue = String(action.dropFirst(13))
                panel.search.sendAction(panel.search.action!, to: panel.search.target)
                if panel.groupID == old { next() }
            } else {
                switch action {
                case "open-member": click(panel.open)
                case "add-member": click(panel.add)
                case "unlink": click(panel.remove); next()
                case "keep-link": click(panel.keep); next()
                case "confirm-unlink": click(panel.confirmRemove)
                case "close-links": click(panel.close)
                default: fatalError("Unknown browser action \(action)")
                }
            }
            return true
        }
        switch action {
        case "mark": click(app.ui.mark)
        case "mark-last": click(app.ui.panel.linkLast)
        case "clear-mark": click(app.ui.unmark)
        case "related": click(app.ui.linkedWork)
        case "jump": click(app.ui.jump)
        case "back": click(app.ui.back)
        default: return false
        }
        return true
    }
}
