import AppKit

@MainActor
enum CheckpointProbe {
    static func record(_ app: Application, into data: inout [String: Any]) {
        let checks = app.checkpoints
        let bar = app.ui.history.checks
        data["checkState"] = checks.state
        data["checkStatus"] = bar.status.stringValue
        data["checkSheet"] = checks.sheet != nil
        data["checkWarning"] = checks.sheet?.status.stringValue ?? ""
        data["checkExample"] = checks.saved?.example ?? false
        data["checkButtons"] = bar.review.isEnabled
        data["checkCued"] = bar.cued.state == .on
        data["canSaveCheck"] = checks.sheet?.confirm.isEnabled ?? false
        data["canForgetCheck"] = checks.sheet?.forget.isEnabled ?? false
        data["newCount"] = checks.count
        data["newRows"] = checks.visible
        data["priorRows"] = checks.prior
        let table = app.ui.history.table
        let column = table.column(withIdentifier: NSUserInterfaceItemIdentifier("Since"))
        if !checks.visible.isEmpty {
            precondition(column >= 0 && !table.tableColumns[column].isHidden)
            let visible = table.rows(in: table.visibleRect)
            for row in checks.visible where NSLocationInRange(row, visible) {
                let cell = table.view(atColumn: column, row: row, makeIfNecessary: true) as? NSTextField
                precondition(cell?.stringValue == "New", "New marker missing from visible row")
            }
        }
    }

    static func handle(_ action: String, in app: Application, output: URL, next: () -> Void) -> Bool {
        func click(_ button: NSButton) {
            precondition(button.isEnabled && !button.isHidden, "Inactive checkpoint control: \(action)")
            button.performClick(nil)
        }
        if let sheet = app.checkpoints.sheet {
            switch action {
            case "check-cancel": click(sheet.cancel)
            case "check-ack": click(sheet.acknowledge); next()
            case "check-forget": click(sheet.forget)
            case "check-save": click(sheet.confirm)
            case "check-save-drift":
                let gate = output.appendingPathComponent("continue")
                let deadline = Date().addingTimeInterval(12)
                while !FileManager.default.fileExists(atPath: gate.path) {
                    precondition(Date() < deadline, "Fixture did not move the synthetic reference")
                    Thread.sleep(forTimeInterval: 0.01)
                }
                click(sheet.confirm)
            default: fatalError("Unexpected checkpoint operation: \(action)")
            }
            return true
        }
        let bar = app.ui.history.checks
        switch action {
        case "checkpoint": click(bar.review)
        case "new-cues": click(bar.cued); next()
        case "new-next", "new-prev":
            click(action == "new-next" ? bar.next : bar.previous)
            if !app.readingMore { next() }
        default: return false
        }
        return true
    }
}
