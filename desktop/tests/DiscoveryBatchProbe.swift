import AppKit

@MainActor
enum DiscoveryBatchProbe {
    static func record(_ app: Application, into info: inout [String: Any]) {
        guard let panel = app.spacePicker?.discovery, let scan = panel.result else { return }
        if scan.rows.indices.contains(panel.table.selectedRow) {
            info["scanFocused"] = scan.rows[panel.table.selectedRow].path
        }
        info["scanCompleted"] = panel.completed
        info["scanNext"] = panel.nextBatch.map { scan.rows[$0].path }
        info["scanCanTrack"] = panel.trackFamily.isEnabled
        info["scanRegisterTitle"] = panel.register.title
    }

    static func handle(_ action: String, in app: Application, root: URL, next: () -> Void) -> Bool {
        guard let panel = app.spacePicker?.discovery, let scan = panel.result else { return false }
        let parts = action.split(separator: " ", maxSplits: 1)
        let button: NSButton
        switch parts.first {
        case "m-scan-every": button = panel.selectEvery
        case "m-scan-family", "m-scan-track", "m-scan-focus":
            let path = root.path + "/" + String(parts[1])
            let row = scan.rows.firstIndex { $0.path.utf8.elementsEqual(path.utf8) }!
            panel.table.selectRowIndexes([row], byExtendingSelection: false)
            panel.table.scrollRowToVisible(row)
            if parts.first == "m-scan-focus" { next(); return true }
            button = parts.first == "m-scan-family" ? panel.selectFamily : panel.trackFamily
        case "m-register-stop":
            panel.register.performClick(nil)
            precondition(panel.stop.isEnabled)
            panel.stop.sendAction(panel.stop.action!, to: panel.stop.target)
            return true
        default: return false
        }
        precondition(button.isEnabled && !button.isHidden, "Inactive discovery control: \(action)")
        button.performClick(nil)
        if button !== panel.trackFamily { next() }
        return true
    }
}
