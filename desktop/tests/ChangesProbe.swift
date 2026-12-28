import AppKit

@MainActor
enum ChangesProbe {
    private static let scopes = ["all", "staged", "unstaged"]

    static func record(_ ui: HistoryWindow, into info: inout [String: Any]) {
        let pane = ui.changes
        info["changeOpen"] = pane.visible
        guard pane.visible else { return }
        info["changeScope"] = scopes[ui.panel.changeScope.selectedSegment]
        info["changePath"] = pane.selected?.path ?? ""
        info["changeSide"] = pane.side?.rawValue ?? ""
        info["changePatch"] = pane.patch.string
        info["changeStatus"] = pane.status.stringValue
        info["changeTarget"] = pane.targetPath
        info["changeBackgroundRefs"] = ui.refs.browse.isEnabled
        info["changeBackgroundMark"] = ui.mark.isEnabled
    }

    static func handle(_ action: String, ui: HistoryWindow, next: () -> Void) -> Bool {
        let words = action.split(separator: " ", maxSplits: 1)
        let value = words.count == 2 ? String(words[1]) : ""
        switch words.first {
        case "changes", "changes-back":
            precondition(ui.changes.visible == (action == "changes-back") && ui.panel.changesButton.isEnabled)
            ui.panel.changesButton.performClick(nil)
            return true
        case "changes-refresh":
            precondition(ui.changes.visible && ui.changes.refresh.isEnabled)
            ui.changes.refresh.performClick(nil)
            return true
        case "change-path":
            precondition(ui.panel.focusChange(path: value), "Change is not visible")
        case "change-filter", "change-side":
            let filter = words.first == "change-filter"
            let control = filter ? ui.panel.changeScope : ui.changes.versions
            let index = scopes.firstIndex(of: value)! - (filter ? 0 : 1)
            precondition(ui.changes.visible && control.isEnabled && control.isEnabled(forSegment: index))
            control.selectedSegment = index
            control.sendAction(control.action!, to: control.target)
        default: return false
        }
        if !ui.changes.pending { next() }
        return true
    }
}
