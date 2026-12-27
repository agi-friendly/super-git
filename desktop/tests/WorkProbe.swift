import AppKit

// Compiled only into the offscreen fixture driver.
@MainActor
enum WorkProbe {
    private static let env = ProcessInfo.processInfo.environment
    private static var crashAfter: Int?

    static func afterReceipt(_ index: Int) {
        if crashAfter == index {
            // Simulate process loss after Git returns success but before
            // the coordinator can mark that target as completed.
            _exit(86)
        }
    }

    static func record(_ app: Application, into info: inout [String: Any]) {
        info["workTitle"] = app.ui.work.title
        guard let dashboard = app.work.dashboard else { return }
        info["workStatus"] = dashboard.status.stringValue
        info["workDetail"] = dashboard.detail.stringValue
        info["workStart"] = dashboard.start.isEnabled
        info["workCanReview"] = dashboard.review.isEnabled
        info["workCanOpenTab"] = !dashboard.openTab.isHidden && dashboard.openTab.isEnabled
        info["workSessionWarning"] = dashboard.sessionWarning.isHidden ? "" : dashboard.sessionWarning.stringValue
        info["workExecute"] = dashboard.execute.isEnabled
        info["workVerify"] = dashboard.verify.isEnabled
        info["workRetryLink"] = dashboard.link.isEnabled
        info["workRow"] = dashboard.selected ?? -1
        info["workRows"] = dashboard.table.numberOfRows
        info["workNew"] = dashboard.newWork.isEnabled
        info["workChoices"] = (0..<dashboard.table.numberOfRows).compactMap { index -> Bool? in
            let row = dashboard.table.view(atColumn: 0, row: index, makeIfNecessary: true) as? NSStackView
            return (row?.arrangedSubviews.first as? NSButton)?.isEnabled
        }
        if let run = app.work.run {
            info["workID"] = run.id.uuidString
            info["workName"] = run.name
            info["workTargets"] = run.targets.map { $0.location.folder }
            info["workStates"] = run.targets.map { $0.status.rawValue }
            info["workCommits"] = run.targets.map { $0.receipt?.commit ?? "" }
            info["workLinked"] = run.linkedCount
        }
        if let sheet = app.work.sheet {
            info["workDiff"] = sheet.diffText.string
            info["workConfirm"] = sheet.confirm.isEnabled
            info["workReview"] = sheet.statusText.string
        }
    }

    static func handle(_ action: String, in app: Application, next: () -> Void) -> Bool {
        func click(_ button: NSButton) {
            precondition(button.isEnabled && !button.isHidden, "Inactive work control: \(action)")
            button.performClick(nil)
        }
        if action == "work" {
            click(app.ui.work)
            return true
        }
        guard let panel = app.work.dashboard else { return false }
        if let sheet = app.work.sheet {
            switch action {
            case "approve":
                precondition(!sheet.confirm.isEnabled)
                click(sheet.acknowledge)
                click(sheet.confirm)
            case "inspect-working":
                sheet.tabs.selectedSegment = 1
                sheet.tabs.sendAction(sheet.tabs.action!, to: sheet.tabs.target)
                next()
            case "cancel-review": click(sheet.cancel)
            default: fatalError("Unexpected review action: \(action)")
            }
            return true
        }
        if action.hasPrefix("work-name ") || action.hasPrefix("shared ") {
            let field = action.hasPrefix("shared ") ? panel.shared : panel.name
            field.stringValue = String(action.dropFirst(field === panel.shared ? 7 : 10))
            panel.controlTextDidChange(Notification(name: NSText.didChangeNotification, object: field))
            next()
        } else if action.hasPrefix("choose ") {
            let index = Int(action.dropFirst(7))!
            let row = panel.table.view(atColumn: 0, row: index, makeIfNecessary: true) as! NSStackView
            click(row.arrangedSubviews.first as! NSButton)
            next()
        } else if action.hasPrefix("target-row ") {
            let index = Int(action.dropFirst(11))!
            panel.table.selectRowIndexes(IndexSet(integer: index), byExtendingSelection: false)
            next()
        } else {
            switch action {
            case "prepare-work": click(panel.start)
            case "review-target": click(panel.review)
            case "open-original": click(panel.openTab)
            case "execute-work", "execute-after-change", "crash-work":
                let root = URL(fileURLWithPath: env["FIXTURE"]!)
                guard let run = app.work.run, run.targets.allSatisfy({
                    URL(fileURLWithPath: $0.location.path).deletingLastPathComponent().path == root.path
                }), FileManager.default.fileExists(atPath: root.appendingPathComponent("expected.json").path)
                else { fatalError("Work writes require disposable checkouts") }
                if action == "execute-after-change" {
                    let flag = URL(fileURLWithPath: env["EVIDENCE"]!).appendingPathComponent("continue")
                    let deadline = Date().addingTimeInterval(12)
                    while !FileManager.default.fileExists(atPath: flag.path) && Date() < deadline {
                        Thread.sleep(forTimeInterval: 0.02)
                    }
                    precondition(FileManager.default.fileExists(atPath: flag.path))
                }
                if action == "crash-work" { crashAfter = 0 }
                click(panel.execute)
            case "check-receipt": click(panel.verify)
            case "work-links": click(panel.openLinks)
            case "retry-links": click(panel.link)
            case "close-work": click(panel.close)
            case "new-work": click(panel.newWork)
            case "ask-end": click(panel.newWork); next()
            case "keep-work": click(panel.keep); next()
            case "end-work": click(panel.confirmEnd)
            default: fatalError("Unknown work action: \(action)")
            }
        }
        return true
    }
}
