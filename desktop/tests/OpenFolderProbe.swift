import AppKit

// Exercise the same completion path as NSOpenPanel, without requesting
// access to a real folder, changing key windows or posting system events.
@MainActor
enum OpenFolderProbe {
    static func record(_ app: Application, into info: inout [String: Any]) {
        guard SelectionProbe.testing else { return }
        info["folderScroll"] = app.ui.history.table.visibleRect.minY
        info["folderTitle"] = app.folderIssue?.issue.headline ?? ""
        guard let sheet = app.folderIssue else { return }
        info["folderCanFind"] = !sheet.find.isHidden && sheet.find.isEnabled
        info["folderGuidance"] = sheet.issue.guidance
        info["folderDetails"] = sheet.diagnostic.isHidden ? "" : sheet.diagnostic.stringValue
        info["folderCanChoose"] = sheet.another.isEnabled && !sheet.another.isHidden
    }

    static func handle(_ action: String, _ app: Application, root: URL, next: () -> Void) -> Bool {
        guard SelectionProbe.testing else { return false }
        if action.hasPrefix("folder-pick ") {
            precondition(app.folderIssue == nil && app.ui.open.isEnabled)
            app.openSelectedFolder(root.appendingPathComponent(String(action.dropFirst(12))).path)
            return true
        }
        guard let sheet = app.folderIssue else { return false }
        switch action {
        case "folder-details":
            sheet.details.performClick(nil)
            next()
        case "folder-cancel":
            sheet.cancel.performClick(nil)
        case "folder-search":
            precondition(!sheet.find.isHidden)
            sheet.find.performClick(nil)
        default: return false
        }
        return true
    }
}
