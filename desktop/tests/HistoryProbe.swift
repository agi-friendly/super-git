import AppKit

@MainActor
enum HistoryProbe {
    static func record(_ app: Application, into data: inout [String: Any]) {
        if let browser = app.past.browser {
            data["records"] = browser.matches.map { $0.run.name }
            data["record"] = browser.record?.run.name ?? ""
            data["recordStatus"] = browser.record?.result ?? ""
            data["historyNotice"] = browser.notice.stringValue
            data["historyText"] = browser.text.string
            data["historyTarget"] = browser.target?.location.folder ?? ""
            data["canResume"] = browser.resume.isEnabled
            data["canInspect"] = browser.inspect.isEnabled
            data["canLink"] = browser.linked.isEnabled
            data["recordedID"] = browser.target?.receipt?.commit ?? ""
        }
        if let sheet = app.overview.fetch.detail ?? app.overview.detail ?? app.past.detail {
            data["commitID"] = sheet.sha.stringValue
            data["evidence"] = sheet.verification.stringValue
            data["fileCount"] = sheet.table.numberOfRows
            data["comparison"] = sheet.comparison.stringValue
            data["selectedPath"] = sheet.selectedPath ?? ""
            data["commitMessage"] = sheet.messageText.string
            data["patch"] = sheet.diffText.string
            data["patchOffset"] = sheet.diffText.selectedRange.location
        }
    }

    static func handle(_ action: String, in app: Application, next: () -> Void) -> Bool {
        func click(_ button: NSButton) {
            precondition(button.isEnabled && !button.isHidden, "Inactive history control: \(action)")
            button.performClick(nil)
        }
        func select(_ table: NSTableView, _ index: Int) {
            precondition(index >= 0 && index < table.numberOfRows)
            table.selectRowIndexes(IndexSet(integer: index), byExtendingSelection: false)
            next()
        }
        func filter(_ field: NSSearchField, _ search: String) {
            field.stringValue = search
            field.sendAction(field.action!, to: field.target)
            next()
        }
        let parts = action.split(separator: " ", maxSplits: 1)
        let value = parts.count > 1 ? String(parts[1]) : ""
        if let sheet = app.overview.fetch.detail ?? app.overview.detail ?? app.past.detail {
            switch parts.first {
            case "close-detail": click(sheet.close)
            case "diff-search": filter(sheet.search, value)
            case "diff-row": select(sheet.table, Int(value)!)
            default: fatalError("Unexpected detail action: \(action)")
            }
            return true
        }
        if let panel = app.past.browser {
            switch parts.first {
            case "past-close": click(panel.close)
            case "command-filter": filter(panel.commandFilter, value)
            case "past-search": filter(panel.search, value)
            case "past-row": select(panel.workTable, Int(value)!)
            case "past-target": select(panel.repoTable, Int(value)!)
            case "past-filter", "period":
                let control = parts.first == "period" ? panel.period : panel.filter
                control.selectItem(at: Int(value)!)
                control.sendAction(control.action!, to: control.target)
                next()
            case "section":
                panel.section.selectedSegment = Int(value)!
                panel.section.sendAction(panel.section.action!, to: panel.section.target)
                next()
            case "one-repo": click(panel.oneRepo); next()
            case "inspect-result": click(panel.inspect)
            case "past-open": click(panel.open)
            case "past-link": click(panel.linked)
            case "continue-work": click(panel.resume)
            default: fatalError("Unexpected history action: \(action)")
            }
            return true
        }
        switch action {
        case "past": click(app.ui.past)
        case "details": click(app.ui.inspect)
        default: return false
        }
        return true
    }
}
