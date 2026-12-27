import AppKit

@MainActor
enum FamilyProbe {
    // Existing "m-add" scripts model a deliberate registration. Exercise
    // the same confirmation button as a user, after the real first read.
    static var confirmSnapshot = false

    static func record(_ app: Application, into info: inout [String: Any]) {
        let picker = app.spacePicker
        let state = picker?.state ?? app.managerState ?? RepoManagerState()
        let panel = picker?.familyReview
        info["familyOpen"] = panel != nil
        info["familyStatus"] = panel?.status.stringValue ?? ""
        info["familyExcluded"] = panel?.snapshot?.excluded ?? 0
        info["familyReady"] = panel?.approve.isEnabled ?? false
        info["familyScopes"] = panel?.roots ?? []
        info["familyRows"] = (panel?.snapshot?.entries ?? []).map { r -> [String: Any] in
            ["path": r.path, "branch": r.branch, "status": r.status, "locked": r.locked,
             "detached": r.detached, "available": r.available, "prunable": r.prunable]
        }
        info["trackedFamilies"] = state.trackedFamilies?.filter { !$0.paused }.count ?? 0
        info["pausedFamilies"] = state.trackedFamilies?.filter(\.paused).count ?? 0
        var states = [String: String]()
        for entry in state.entries { states[entry.location.path] = entry.member?.status }
        info["mgrFamilyStates"] = states
        info["mgrLocked"] = state.entries.filter { $0.member?.locked == true }.map(\.location.path)
        info["mgrDetached"] = state.entries.filter { $0.member?.detached == true }.map(\.location.path)
    }

    static func handle(_ action: String, in app: Application, root: URL, next: () -> Void) -> Bool {
        guard let picker = app.spacePicker else { return false }
        let parts = action.split(separator: " ", maxSplits: 1)
        switch parts.first {
        case "m-refresh":
            precondition(!picker.checking && picker.checkButton.isEnabled)
            picker.checkButton.performClick(nil)
        case "m-track":
            let path = root.path + "/" + parts[1]
            let table = picker.repositories.table
            let i = picker.repositories.visible.firstIndex { $0.location.path.utf8.elementsEqual(path.utf8) }!
            table.selectRowIndexes([i], byExtendingSelection: false)
            precondition(picker.track.isEnabled && !picker.track.isHidden)
            picker.track.performClick(nil)
        case "m-accept-add":
            precondition(picker.review?.confirm.isEnabled == true)
            picker.review?.confirm.performClick(nil)
        default:
            guard let panel = picker.familyReview else { return false }
            switch parts.first {
            case "f-limit": panel.limited.performClick(nil); next()
            case "f-root": panel.addParents([root.appendingPathComponent(String(parts[1])).path]); next()
            case "f-preview": panel.preview.performClick(nil)
            case "f-approve":
                precondition(panel.approve.isEnabled)
                panel.approve.performClick(nil)
            case "f-pause":
                precondition(!panel.pause.isHidden && panel.pause.isEnabled)
                panel.pause.performClick(nil)
            case "f-cancel": panel.cancel.performClick(nil)
            default: return false
            }
        }
        return true
    }
}
