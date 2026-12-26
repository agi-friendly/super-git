import AppKit

@MainActor
enum OverviewProbe {
    static func record(_ app: Application, into data: inout [String: Any]) {
        guard let panel = app.overview.panel else { return }
        data["overview"] = panel.rows.map { row -> [String: Any] in
            var value: [String: Any] = ["folder": row.folder, "viewed": row.viewed,
                                        "pinned": row.pinned, "error": row.error ?? ""]
            if let snapshot = row.snapshot {
                let encoded = try! JSONEncoder().encode(snapshot)
                let fields = try! JSONSerialization.jsonObject(with: encoded) as! [String: Any]
                for (key, field) in fields where !["path", "gitDir", "recent", "incoming"].contains(key) {
                    value[key] = field
                }
            }
            return value
        }
        data["ovMatches"] = panel.matches.map {
            ["folder": $0.checkout.location.folder, "sha": $0.commit.sha, "author": $0.commit.author, "subject": $0.commit.subject]
        }
        data["ovFocused"] = panel.change?.commit.sha ?? ""
        data["ovRow"] = panel.worktrees.table.selectedRow
        data["ovSummary"] = panel.summary.stringValue
        data["ovNotice"] = panel.notice.stringValue
        data["ovCount"] = panel.count.stringValue
        data["ovSearch"] = panel.search.stringValue
        data["ovAuthor"] = panel.author.stringValue
        data["ovNoKey"] = panel.noKey.state == .on
        data["ovCanOpen"] = panel.open.isEnabled
        data["ovCanInspect"] = panel.inspect.isEnabled
    }

    static func handle(_ action: String, in app: Application, output: URL, next: () -> Void) -> Bool {
        func click(_ button: NSButton) {
            precondition(button.isEnabled && !button.isHidden, "Inactive control: \(action)")
            button.performClick(nil)
        }
        if action == "overview" {
            click(app.ui.overview)
            return true
        }
        guard let panel = app.overview.panel, app.overview.detail == nil, !app.overview.fetch.active else { return false }
        let parts = action.split(separator: " ", maxSplits: 1)
        let value = parts.count > 1 ? String(parts[1]) : ""
        switch parts.first {
        case "ov-close": click(panel.close)
        case "ov-open": click(panel.open)
        case "ov-details": click(panel.inspect)
        case "ov-refresh": click(panel.refresh)
        case "ov-save": click(panel.save); next()
        case "ov-reset": click(panel.reset); next()
        case "ov-no-key": click(panel.noKey); next()
        case "ov-drift":
            let deadline = Date().addingTimeInterval(10)
            while !FileManager.default.fileExists(atPath: output.appendingPathComponent("continue").path) {
                precondition(Date() < deadline, "Synthetic reference did not change")
                Thread.sleep(forTimeInterval: 0.01)
            }
            click(panel.inspect)
        case "ov-row", "ov-pick":
            let table = parts.first == "ov-row" ? panel.worktrees.table : panel.table
            let row = Int(value)!
            precondition((0..<table.numberOfRows).contains(row))
            table.selectRowIndexes(IndexSet(integer: row), byExtendingSelection: false)
            next()
        case "ov-scope", "ov-feed":
            let control = parts.first == "ov-scope" ? panel.scope : panel.feed
            control.selectedSegment = Int(value)!
            control.sendAction(control.action!, to: control.target)
            next()
        case "ov-author", "ov-search":
            let field = parts.first == "ov-author" ? panel.author : panel.search
            field.stringValue = value
            field.sendAction(field.action!, to: field.target)
            next()
        default: fatalError("Unexpected overview action: \(action)")
        }
        return true
    }
}
